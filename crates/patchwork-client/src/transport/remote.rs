//! A transport over a Patchwork's socket, as the phone reaches the desktop.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::ops::ControlFlow;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use patchwork_protocol::capability::{
    CAP_HEADER, CAP_PARAM, Capabilities, FEATURES_HEADER, FEATURES_PARAM, MIN_CAP_HEADER,
    MIN_CAP_PARAM,
};
use patchwork_protocol::devices::{Claimed, DeviceAbout};
use patchwork_protocol::frames::{Answer, ErrorMessage, Failure, Rejected};
use patchwork_protocol::pushes::Push;
use patchwork_socket::{Waiter, Waker};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Bytes, HandshakeError, Message, WebSocket};
use url::Url;

use super::{Answered, Arrival, ClientError, CloseSink, Ended, PushSink, Transport};

/// The longest answer or push taken from a Patchwork. It is the paired computer, so this only
/// guards against a broken frame: a long chat's messages are megabytes.
const MAX_MESSAGE: usize = 256 * 1024 * 1024;

/// The close code a server sends when it refuses a token.
const UNAUTHORIZED: u16 = 4401;
/// How long a write, the opening handshake, or an HTTP request may take.
const IO_TIMEOUT: Duration = Duration::from_secs(15);
/// How long reaching the address may take, so one that never answers fails soon enough to try
/// again.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the Patchwork may say nothing before it is asked whether it is still there.
const QUIET: Duration = Duration::from_secs(30);
/// How long the Patchwork has to answer that before the connection counts as lost.
const SILENT: Duration = Duration::from_secs(10);
/// The method a new device claims a pairing code with, the one a request without a token may
/// call.
const CLAIM: &str = "auth.pair.claim";

/// The socket's stream, plain or over TLS.
type Socket = WebSocket<MaybeTlsStream<TcpStream>>;
/// The calls sent and not yet answered, by the id each was sent with.
type Waiting = HashMap<u64, Sender<Result<Answered, ClientError>>>;

/// A call waiting to be sent, and where its answer goes.
struct Call {
    method: String,
    /// The params as JSON text.
    params: String,
    reply: Sender<Result<Answered, ClientError>>,
}

/// What the transport and its socket's thread share.
#[derive(Default)]
struct Shared {
    sinks: Mutex<Vec<PushSink>>,
    ending: Mutex<Ending>,
}

/// How the connection ended, once it has, and who is told when it does.
#[derive(Default)]
struct Ending {
    ended: Option<Ended>,
    told: Vec<CloseSink>,
}

impl Shared {
    /// Hands what came to the sinks.
    fn hand(&self, arrival: Arrival) {
        let sinks = self.sinks.lock().unwrap_or_else(PoisonError::into_inner);
        if let [only] = sinks.as_slice() {
            only(arrival);
        } else {
            for sink in sinks.iter() {
                sink(arrival.clone());
            }
        }
    }

    /// Keeps how the connection ended and tells everyone waiting to know.
    fn end(&self, how: Ended) {
        let told = {
            let mut ending = self.ending.lock().unwrap_or_else(PoisonError::into_inner);
            ending.ended = Some(how);
            std::mem::take(&mut ending.told)
        };
        for tell in told {
            tell(how);
        }
    }
}

/// A Patchwork reached over its socket at `/ws`.
///
/// A thread of its own owns the socket. It sleeps until the Patchwork sends something or a call
/// is handed to it, so a call goes out the moment it is made and nothing runs while nothing
/// happens. Dropping the transport closes the socket.
pub struct RemoteTransport {
    /// Where calls go; taken when the transport is dropped, which ends the thread.
    calls: Mutex<Option<Sender<Call>>>,
    /// Wakes the socket's thread to send a call.
    waker: Waker,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for RemoteTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteTransport").finish_non_exhaustive()
    }
}

impl RemoteTransport {
    /// Connects to the Patchwork at `base_url`, such as `http://192.168.1.5:7703`, with a
    /// paired device's `token`.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError::InvalidUrl`] for an address that is not one, or why the socket
    /// did not open.
    pub fn connect(base_url: &str, token: &str) -> Result<Self, ClientError> {
        let url = socket_url(base_url, token)?;
        let stream = reach(&url)?;
        stream.set_nodelay(true)?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let connected =
            tungstenite::client_tls_with_config(url.as_str(), stream, Some(config), None);
        let (socket, _) = connected.map_err(|e| match e {
            HandshakeError::Failure(error) => ClientError::from(error),
            HandshakeError::Interrupted(_) => ClientError::Io(ErrorKind::TimedOut.into()),
        })?;
        let Some(stream) = tcp_stream(&socket) else {
            return Err(ClientError::Io(ErrorKind::Unsupported.into()));
        };
        // From here the thread waits on the waiter, and reads only what is there.
        stream.set_read_timeout(None)?;
        let waiter = Waiter::new(stream)?;
        let waker = waiter.waker();
        let (calls, received) = mpsc::channel();
        let shared: Arc<Shared> = Arc::default();
        let running = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("patchwork-remote".into())
            .spawn(move || {
                let how = run(socket, waiter, &received, &running);
                // Calls made from here on fail at once rather than wait for an answer.
                drop(received);
                running.end(how);
            })?;
        Ok(Self {
            calls: Mutex::new(Some(calls)),
            waker,
            shared,
        })
    }

    /// Claims pairing `code` at the Patchwork at `base_url`, as the device `name` on
    /// `platform` (such as `android`), which says `about` itself. The answer holds the
    /// device's token, shown only once.
    ///
    /// # Errors
    ///
    /// Returns the Patchwork's message for a wrong or expired code, or why it could not be
    /// reached.
    pub fn pair(
        base_url: &str,
        code: &str,
        name: &str,
        platform: &str,
        about: &DeviceAbout,
    ) -> Result<Claimed, ClientError> {
        let base = http_base(base_url)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(IO_TIMEOUT))
            .http_status_as_error(false)
            .build()
            .into();
        let payload = json!({
            "id": 1,
            "method": CLAIM,
            "params": {
                "code": code,
                "name": name,
                "platform": platform,
                "model": about.model,
                "os": about.os,
                "appVersion": about.app_version,
            },
        });
        let caps = Capabilities::current();
        let mut response = agent
            .post(&format!("{base}/rpc"))
            .header("Content-Type", "application/json")
            .header(CAP_HEADER, &caps.current.to_string())
            .header(MIN_CAP_HEADER, &caps.min.to_string())
            .header(FEATURES_HEADER, &caps.features.bits().to_string())
            .send(payload.to_string())?;
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_string()?;
        if status == 401 {
            let message = serde_json::from_str::<Rejected>(&body)
                .map_or_else(|_| "Unauthorized".to_string(), |r| r.error.message);
            return Err(ClientError::Unauthorized(message));
        }
        if status != 200 {
            return Err(ClientError::HttpStatus { status, body });
        }
        let raw: Value = serde_json::from_str(&body)?;
        if raw.get("error").is_some() {
            let failure: Failure = serde_json::from_value(raw)?;
            return Err(ClientError::Rpc(failure.error.message));
        }
        let answer: Answer = serde_json::from_value(raw)?;
        Ok(serde_json::from_value(answer.result)?)
    }
}

impl Transport for RemoteTransport {
    fn call_json(&self, method: &str, params: String) -> Result<Answered, ClientError> {
        let (reply, answer) = mpsc::channel();
        let call = Call {
            method: method.to_string(),
            params,
            reply,
        };
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .ok_or(ClientError::Closed(None))?
            .send(call)
            .map_err(|_closed| ClientError::Closed(None))?;
        self.waker.wake();
        answer.recv().map_err(|_closed| ClientError::Closed(None))?
    }

    fn subscribe(&self, sink: PushSink) {
        self.shared
            .sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(sink);
    }

    fn on_close(&self, told: CloseSink) {
        let ended = {
            let mut ending = self
                .shared
                .ending
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(how) = ending.ended else {
                ending.told.push(told);
                return;
            };
            how
        };
        told(ended);
    }
}

impl Drop for RemoteTransport {
    fn drop(&mut self) {
        // With no one left to call, the thread closes the socket as soon as it looks.
        drop(
            self.calls
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        self.waker.wake();
    }
}

/// A frame from the Patchwork, read in one pass: an answer has `id` and `result` or `error`, a
/// push has `push`, `data` and `seq`. The result and the data stay as the text they came in,
/// for whoever takes them to read as their own type.
#[derive(Deserialize)]
struct Incoming<'a> {
    #[serde(borrow, default)]
    push: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    data: Option<&'a RawValue>,
    #[serde(default)]
    seq: Option<u64>,
    #[serde(default)]
    id: Option<u64>,
    #[serde(borrow, default)]
    result: Option<&'a RawValue>,
    #[serde(default)]
    error: Option<ErrorMessage>,
}

/// What the socket's thread keeps between frames.
struct Taking<'a> {
    waiting: Waiting,
    shared: &'a Shared,
    /// How many frames have come.
    at: u64,
    /// The number of the last push.
    seq: Option<u64>,
}

impl Taking<'_> {
    /// Hands an answer to its call, or a push to the sinks.
    fn frame(&mut self, text: &str) {
        self.at += 1;
        let frame = match serde_json::from_str::<Incoming>(text) {
            Ok(frame) => frame,
            Err(error) => {
                log::warn!("a frame from the Patchwork did not read: {error}");
                return;
            }
        };
        if let Some(name) = frame.push {
            if let Some(seq) = frame.seq {
                let missed = self.seq.is_some_and(|last| seq != last + 1);
                self.seq = Some(seq);
                if missed {
                    self.shared.hand(Arrival::Gap);
                }
            }
            let data = frame.data.map_or("null", RawValue::get);
            match Push::from_json(&name, data) {
                Ok(Some(push)) => self.shared.hand(Arrival::Push { at: self.at, push }),
                Ok(None) => {}
                Err(error) => log::warn!("the push {name} did not read: {error}"),
            }
            return;
        }
        let Some(reply) = frame.id.and_then(|id| self.waiting.remove(&id)) else {
            return;
        };
        let answer = match frame.error {
            Some(error) => Err(ClientError::Rpc(error.message)),
            None => Ok(Answered {
                result: frame.result.map_or("null", RawValue::get).to_string(),
                at: self.at,
            }),
        };
        let _ = reply.send(answer);
    }
}

/// Runs the socket until it closes or the transport is dropped, and says how it ended.
fn run(mut socket: Socket, mut waiter: Waiter, calls: &Receiver<Call>, shared: &Shared) -> Ended {
    let mut taking = Taking {
        waiting: HashMap::new(),
        shared,
        at: 0,
        seq: None,
    };
    let mut next_id = 1_u64;
    // When the Patchwork last said anything, or was last asked whether it is there.
    let mut heard = Instant::now();
    let mut asked = false;
    // What came with the handshake is read already, and the socket will not say it is there.
    let mut unread = true;
    let how = loop {
        loop {
            match calls.try_recv() {
                Ok(call) => {
                    let id = next_id;
                    next_id += 1;
                    match socket.send(Message::text(request(id, &call))) {
                        Ok(()) => {
                            taking.waiting.insert(id, call.reply);
                        }
                        Err(e) => {
                            let _ = call.reply.send(Err(e.into()));
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Ended::Lost;
                }
            }
        }
        let allowed = if asked { SILENT } else { QUIET };
        let left = (heard + allowed).saturating_duration_since(Instant::now());
        if left.is_zero() {
            if asked {
                log::info!("the Patchwork stopped answering, so the connection counts as lost");
                break Ended::Lost;
            }
            if let Err(error) = socket.send(Message::Ping(Bytes::new())) {
                log::info!("the Patchwork connection closed: {error}");
                break Ended::Lost;
            }
            asked = true;
            heard = Instant::now();
            continue;
        }
        if !std::mem::take(&mut unread) {
            match waiter.wait(Some(left)) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(error) => {
                    log::warn!("could not wait on the Patchwork connection: {error}");
                    break Ended::Lost;
                }
            }
        }
        let mut closed = None;
        let read = waiter.read_ready(&mut socket, |message| match message {
            Message::Text(text) => {
                taking.frame(text.as_str());
                ControlFlow::Continue(())
            }
            Message::Close(frame) => {
                closed = Some(match frame {
                    Some(f) if u16::from(f.code) == UNAUTHORIZED => Ended::Unauthorized,
                    _ => Ended::Lost,
                });
                ControlFlow::Break(())
            }
            _ => ControlFlow::Continue(()),
        });
        heard = Instant::now();
        asked = false;
        if let Some(how) = closed {
            log::info!("the Patchwork closed the connection ({how:?})");
            break how;
        }
        if let Err(error) = read {
            log::info!("the Patchwork connection closed: {error}");
            break Ended::Lost;
        }
    };
    for (_, reply) in taking.waiting.drain() {
        let _ = reply.send(Err(ClientError::Closed(None)));
    }
    how
}

/// A call's frame as the text sent.
fn request(id: u64, call: &Call) -> String {
    // A method's name is a JSON string once quoted; names with a quote or a backslash in them
    // are written escaped.
    let method = serde_json::to_string(&call.method).unwrap_or_else(|_| "\"\"".into());
    let params = if call.params.is_empty() {
        "{}"
    } else {
        call.params.as_str()
    };
    format!(r#"{{"id":{id},"method":{method},"params":{params}}}"#)
}

/// Opens a TCP connection to the address `url` names, trying each address it resolves to.
fn reach(url: &Url) -> Result<TcpStream, ClientError> {
    let mut failed = None;
    for address in url.socket_addrs(|| None)? {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => failed = Some(error),
        }
    }
    Err(ClientError::Io(
        failed.unwrap_or_else(|| ErrorKind::NotFound.into()),
    ))
}

/// The base address without a trailing slash, checked to be `http` or `https`.
fn http_base(base_url: &str) -> Result<String, ClientError> {
    let url =
        Url::parse(base_url).map_err(|e| ClientError::InvalidUrl(format!("{base_url}: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ClientError::InvalidUrl(format!(
            "unsupported scheme `{}`",
            url.scheme()
        )));
    }
    Ok(base_url.trim_end_matches('/').to_string())
}

/// The socket's address for `base_url`, with `token`.
fn socket_url(base_url: &str, token: &str) -> Result<Url, ClientError> {
    let mut url =
        Url::parse(base_url).map_err(|e| ClientError::InvalidUrl(format!("{base_url}: {e}")))?;
    let scheme = match url.scheme() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        other => {
            return Err(ClientError::InvalidUrl(format!(
                "unsupported scheme `{other}`"
            )));
        }
    };
    url.set_scheme(scheme)
        .map_err(|()| ClientError::InvalidUrl(base_url.to_string()))?;
    let path = url.path().trim_end_matches('/');
    if !path.ends_with("/ws") {
        url.set_path(&format!("{path}/ws"));
    }
    let caps = Capabilities::current();
    url.query_pairs_mut()
        .append_pair("token", token)
        .append_pair(CAP_PARAM, &caps.current.to_string())
        .append_pair(MIN_CAP_PARAM, &caps.min.to_string())
        .append_pair(FEATURES_PARAM, &caps.features.bits().to_string());
    Ok(url)
}

/// The TCP stream under the socket, for its timeouts and for waiting on it.
fn tcp_stream(socket: &Socket) -> Option<&TcpStream> {
    match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => Some(stream),
        MaybeTlsStream::Rustls(stream) => Some(stream.get_ref()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::capability::{CAP_PARAM, Capabilities, FEATURES_PARAM, MIN_CAP_PARAM};

    use super::socket_url;

    #[test]
    fn socket_url_carries_token_and_current_capabilities() {
        let url = socket_url("http://127.0.0.1:7703", "tok").expect("valid socket url");
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        let caps = Capabilities::current();
        assert!(pairs.contains(&("token".into(), "tok".into())));
        assert!(pairs.contains(&(CAP_PARAM.into(), caps.current.to_string())));
        assert!(pairs.contains(&(MIN_CAP_PARAM.into(), caps.min.to_string())));
        assert!(pairs.contains(&(FEATURES_PARAM.into(), caps.features.bits().to_string())));
    }

    fn answering_server() -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("a bound address").port();
        let serving = std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let Ok(mut socket) = tungstenite::accept(stream) else {
                return;
            };
            while let Ok(message) = socket.read() {
                let tungstenite::Message::Text(text) = message else {
                    continue;
                };
                let Ok(frame) = serde_json::from_str::<serde_json::Value>(text.as_str()) else {
                    continue;
                };
                let answer = serde_json::json!({ "id": frame["id"], "result": frame["params"] });
                if socket
                    .send(tungstenite::Message::text(answer.to_string()))
                    .is_err()
                {
                    return;
                }
            }
        });
        (format!("http://127.0.0.1:{port}"), serving)
    }

    /// A server that takes one socket and hands it to `serve`.
    fn serving(
        serve: impl FnOnce(tungstenite::WebSocket<std::net::TcpStream>) + Send + 'static,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("a bound address").port();
        let thread = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("a connection");
            serve(tungstenite::accept(stream).expect("a handshake"));
        });
        (format!("http://127.0.0.1:{port}"), thread)
    }

    #[test]
    fn pushes_and_answers_are_numbered_as_they_came_and_a_missed_push_is_told() {
        use std::sync::mpsc;

        use patchwork_protocol::pushes::{ChatGone, Push};

        use super::{Arrival, RemoteTransport, Transport as _};

        let (address, server) = serving(|mut socket| {
            let request = socket.read().expect("a request");
            assert!(
                request
                    .to_text()
                    .expect("text")
                    .contains(r#""method":"go""#)
            );
            for (seq, id) in [(7, "a"), (8, "b"), (10, "c")] {
                let push =
                    format!(r#"{{"push":"chat.deleted","data":{{"id":"{id}"}},"seq":{seq}}}"#);
                socket.send(tungstenite::Message::text(push)).expect("sent");
            }
            let unknown = r#"{"push":"future.event","data":{},"seq":11}"#;
            socket
                .send(tungstenite::Message::text(unknown))
                .expect("sent");
            let answer = r#"{"id":1,"result":null}"#;
            socket
                .send(tungstenite::Message::text(answer))
                .expect("sent");
            let _ = socket.read();
        });
        let transport = RemoteTransport::connect(&address, "tok").expect("a socket");
        let (arrivals, arrived) = mpsc::channel();
        transport.subscribe(Box::new(move |arrival| {
            let _ = arrivals.send(arrival);
        }));
        let answered = transport.call_json("go", String::new()).expect("an answer");
        assert_eq!((answered.result.as_str(), answered.at), ("null", 5));
        let gone = |at, id: &str| Arrival::Push {
            at,
            push: Push::ChatDeleted(ChatGone { id: id.into() }),
        };
        let came: Vec<Arrival> = arrived.try_iter().collect();
        assert_eq!(
            came,
            [gone(1, "a"), gone(2, "b"), Arrival::Gap, gone(3, "c")]
        );
        drop(transport);
        server.join().expect("the server ends with the socket");
    }

    #[test]
    fn a_repeated_or_restarted_push_number_is_told_as_missed() {
        use std::sync::mpsc;

        use patchwork_protocol::pushes::{ChatGone, Push};

        use super::{Arrival, RemoteTransport, Transport as _};

        let (address, server) = serving(|mut socket| {
            let _ = socket.read().expect("a request");
            for (seq, id) in [(4, "a"), (4, "b"), (1, "c"), (2, "d")] {
                let push =
                    format!(r#"{{"push":"chat.deleted","data":{{"id":"{id}"}},"seq":{seq}}}"#);
                socket.send(tungstenite::Message::text(push)).expect("sent");
            }
            socket
                .send(tungstenite::Message::text(r#"{"id":1,"result":null}"#))
                .expect("sent");
            let _ = socket.read();
        });
        let transport = RemoteTransport::connect(&address, "tok").expect("a socket");
        let (arrivals, arrived) = mpsc::channel();
        transport.subscribe(Box::new(move |arrival| {
            let _ = arrivals.send(arrival);
        }));
        transport.call_json("go", String::new()).expect("an answer");
        let gone = |at, id: &str| Arrival::Push {
            at,
            push: Push::ChatDeleted(ChatGone { id: id.into() }),
        };
        let came: Vec<Arrival> = arrived.try_iter().collect();
        assert_eq!(
            came,
            [
                gone(1, "a"),
                Arrival::Gap,
                gone(2, "b"),
                Arrival::Gap,
                gone(3, "c"),
                gone(4, "d")
            ]
        );
        drop(transport);
        server.join().expect("the server ends with the socket");
    }

    #[test]
    fn a_refused_token_is_told_apart_from_a_lost_connection() {
        use std::sync::mpsc;
        use std::time::Duration;

        use tungstenite::protocol::frame::CloseFrame;
        use tungstenite::protocol::frame::coding::CloseCode;

        use super::{ClientError, Ended, RemoteTransport, Transport as _};

        let (address, server) = serving(|mut socket| {
            let _ = socket.close(Some(CloseFrame {
                code: CloseCode::from(super::UNAUTHORIZED),
                reason: "Unauthorized".into(),
            }));
            while socket.read().is_ok() {}
        });
        let transport = RemoteTransport::connect(&address, "tok").expect("a socket");
        let (told, ended) = mpsc::channel();
        let tell = told.clone();
        transport.on_close(Box::new(move |how| {
            let _ = tell.send(how);
        }));
        let how = ended.recv_timeout(Duration::from_secs(5)).expect("told");
        assert_eq!(how, Ended::Unauthorized);
        // Whoever asks after it ended is told at once, and calls fail rather than wait.
        transport.on_close(Box::new(move |how| {
            let _ = told.send(how);
        }));
        assert_eq!(ended.try_recv(), Ok(Ended::Unauthorized));
        assert!(matches!(
            transport.call_json("go", String::new()),
            Err(ClientError::Closed(_))
        ));
        server.join().expect("the server ends with the socket");

        let (address, server) = serving(drop);
        let transport = RemoteTransport::connect(&address, "tok").expect("a socket");
        let (told, ended) = mpsc::channel();
        transport.on_close(Box::new(move |how| {
            let _ = told.send(how);
        }));
        let how = ended.recv_timeout(Duration::from_secs(5)).expect("told");
        assert_eq!(how, Ended::Lost);
        server.join().expect("the server thread");
    }

    #[test]
    fn calls_one_after_another_do_not_wait_for_a_poll() {
        use super::{RemoteTransport, Transport as _};

        let (address, serving) = answering_server();
        let transport = RemoteTransport::connect(&address, "tok").expect("a socket");
        let started = std::time::Instant::now();
        for n in 0..40 {
            let answered = transport
                .call_json("echo", format!(r#"{{"n":{n}}}"#))
                .expect("an answer");
            assert_eq!(answered.result, format!(r#"{{"n":{n}}}"#));
            assert_eq!(answered.at, n + 1);
        }
        let took = started.elapsed();
        assert!(
            took < std::time::Duration::from_millis(500),
            "40 calls took {took:?}: each waited on a timer"
        );
        drop(transport);
        serving.join().expect("the server ends with the socket");
    }
}
