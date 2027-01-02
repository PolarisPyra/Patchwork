//! A transport over a Patchwork's socket, as the phone reaches the desktop.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::net::TcpStream;
use std::ops::ControlFlow;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use patchwork_protocol::capability::{
    CAP_HEADER, CAP_PARAM, Capabilities, FEATURES_HEADER, FEATURES_PARAM, MIN_CAP_HEADER,
    MIN_CAP_PARAM,
};
use patchwork_protocol::Method;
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

use super::{Answered, Arrival, ClientError, CloseSink, Ended, PushSink};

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
/// How long a liveness probe may wait for the Patchwork's pong before the socket counts as lost.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// Default deadline for an individual RPC awaiting its response frame.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Extended deadline for RPCs that legitimately probe CLIs, check updates, or read large files.
const SLOW_REQUEST_TIMEOUT: Duration = Duration::from_secs(90);
/// The method a new device claims a pairing code with, the one a request without a token may
/// call.
const CLAIM: &str = "auth.pair.claim";

/// Maximum image attachment bytes downloaded over `GET /attachment`.
const MAX_ATTACHMENT_DOWNLOAD_BYTES: u64 = 50 * 1024 * 1024;

/// Raw binary image attachment downloaded over `GET /attachment`.
#[derive(Debug, Clone)]
pub struct BinaryAttachment {
    pub media_type: String,
    pub bytes: Vec<u8>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub thumbnail: bool,
}

/// The socket's stream, plain or over TLS.
type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// An in-flight RPC waiting for its answer frame.
struct PendingRequest {
    method: String,
    at: u64,
    deadline: Instant,
    reply: Sender<Result<Answered, ClientError>>,
}

/// The calls sent and not yet answered, by the id each was sent with.
type Waiting = HashMap<u64, PendingRequest>;

/// Per-method response deadline so a dropped reply never stalls a caller indefinitely.
fn request_timeout(method: &str) -> Duration {
    match method {
        "usage.list"
        | "models.list"
        | "update.status"
        | "update.install"
        | "messages.attachment"
        | "messages.list"
        | "messages.page" => SLOW_REQUEST_TIMEOUT,
        _ => REQUEST_TIMEOUT,
    }
}

/// A call waiting to be sent, or a liveness probe, and where its answer goes.
enum Call {
    Request {
        method: String,
        /// The params as JSON text.
        params: String,
        reply: Sender<Result<Answered, ClientError>>,
    },
    Probe {
        reply: Sender<Result<(), ClientError>>,
    },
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

    /// Downloads an image attachment directly over `GET /attachment` using bearer authorization
    /// so large payloads stay off the WebSocket RPC loop and avoid base64 overhead.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on transport, authorization, size-limit, or HTTP status failures.
    pub fn fetch_attachment_binary(
        base_url: &str,
        token: &str,
        chat_id: &str,
        message_id: &str,
        index: usize,
        max_dimension: Option<u32>,
    ) -> Result<BinaryAttachment, ClientError> {
        let index_str = index.to_string();
        Self::fetch_image_binary(
            base_url,
            token,
            chat_id,
            message_id,
            "index",
            &index_str,
            max_dimension,
        )
    }

    /// Downloads a tool-produced image directly over `GET /attachment?toolId=...` using bearer
    /// authorization so large payloads stay off the WebSocket RPC loop.
    ///
    /// # Errors
    ///
    /// Returns [`ClientError`] on transport, authorization, size-limit, or HTTP status failures.
    pub fn fetch_tool_image_binary(
        base_url: &str,
        token: &str,
        chat_id: &str,
        message_id: &str,
        tool_id: &str,
        max_dimension: Option<u32>,
    ) -> Result<BinaryAttachment, ClientError> {
        Self::fetch_image_binary(
            base_url,
            token,
            chat_id,
            message_id,
            "toolId",
            tool_id,
            max_dimension,
        )
    }

    fn fetch_image_binary(
        base_url: &str,
        token: &str,
        chat_id: &str,
        message_id: &str,
        target_key: &str,
        target_value: &str,
        max_dimension: Option<u32>,
    ) -> Result<BinaryAttachment, ClientError> {
        let base = http_base(base_url)?;
        let mut url = Url::parse(&format!("{base}/attachment"))
            .map_err(|e| ClientError::InvalidUrl(format!("{base_url}: {e}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs
                .append_pair("chatId", chat_id)
                .append_pair("messageId", message_id)
                .append_pair(target_key, target_value);
            if let Some(dim) = max_dimension {
                pairs.append_pair("maxDimension", &dim.to_string());
            }
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(SLOW_REQUEST_TIMEOUT))
            .http_status_as_error(false)
            .build()
            .into();
        let caps = Capabilities::current();
        let mut response = agent
            .get(url.as_str())
            .header("Authorization", &format!("Bearer {token}"))
            .header(CAP_HEADER, &caps.current.to_string())
            .header(MIN_CAP_HEADER, &caps.min.to_string())
            .header(FEATURES_HEADER, &caps.features.bits().to_string())
            .call()?;
        let status = response.status().as_u16();
        if status == 401 {
            return Err(ClientError::Unauthorized("Unauthorized".into()));
        }
        if status != 200 {
            let body = response.body_mut().read_to_string().unwrap_or_default();
            return Err(ClientError::HttpStatus { status, body });
        }
        let media_type = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let width = response
            .headers()
            .get("x-image-width")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u32>().ok());
        let height = response
            .headers()
            .get("x-image-height")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u32>().ok());
        let thumbnail = response
            .headers()
            .get("x-image-thumbnail")
            .and_then(|v| v.to_str().ok())
            == Some("1");
        let mut bytes = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(MAX_ATTACHMENT_DOWNLOAD_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_ATTACHMENT_DOWNLOAD_BYTES {
            return Err(ClientError::Rpc(
                "Attachment exceeded maximum download size".into(),
            ));
        }
        Ok(BinaryAttachment {
            media_type,
            bytes,
            width,
            height,
            thumbnail,
        })
    }
}

impl RemoteTransport {
    /// Calls `method` with `params`, as JSON text, and waits for its answer.
    ///
    /// # Errors
    ///
    /// Returns the error the Patchwork answered with, or why it could not be reached.
    pub fn call_json(&self, method: &str, params: String) -> Result<Answered, ClientError> {
        let (reply, answer) = mpsc::channel();
        let call = Call::Request {
            method: method.to_string(),
            params,
            reply,
        };
        self.send_call(call)?;
        answer.recv().map_err(|_closed| ClientError::Closed(None))?
    }

    /// Asks the Patchwork whether the socket is still alive with a ping/pong round trip. A
    /// socket that does not answer within a couple of seconds counts as lost, so the session
    /// reconnects instead of waiting for the usual idle timeout.
    pub fn probe(&self) -> Result<(), ClientError> {
        let (reply, answer) = mpsc::channel();
        self.send_call(Call::Probe { reply })?;
        answer.recv().map_err(|_closed| ClientError::Closed(None))?
    }

    fn send_call(&self, call: Call) -> Result<(), ClientError> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .ok_or(ClientError::Closed(None))?
            .send(call)
            .map_err(|_closed| ClientError::Closed(None))?;
        self.waker.wake();
        Ok(())
    }

    /// Hands `sink` every push from now on, for as long as the transport lives.
    pub fn subscribe(&self, sink: PushSink) {
        self.shared
            .sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(sink);
    }

    /// Tells `told` how the connection ended, at once when it already has.
    pub fn on_close(&self, told: CloseSink) {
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

    /// Calls the typed method `M`.
    ///
    /// # Errors
    ///
    /// Returns the error the Patchwork answered with, why it could not be reached, or that its
    /// answer is not `M`'s.
    pub fn call<M: Method>(&self, params: &M::Params) -> Result<M::Output, ClientError> {
        self.call_at::<M>(params).map(|(output, _)| output)
    }

    /// Calls the typed method `M`, and says when it was asked, as [`Answered::at`] has it.
    ///
    /// # Errors
    ///
    /// Returns the error the Patchwork answered with, why it could not be reached, or that its
    /// answer is not `M`'s.
    pub fn call_at<M: Method>(&self, params: &M::Params) -> Result<(M::Output, u64), ClientError> {
        let params =
            patchwork_protocol::encode_params_json::<M>(params).map_err(ClientError::Rpc)?;
        let answered = self.call_json(M::NAME, params)?;
        patchwork_protocol::decode_output_json::<M>(&answered.result)
            .map(|output| (output, answered.at))
            .map_err(ClientError::Rpc)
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
                if let Some(id) = serde_json::from_str::<Value>(text)
                    .ok()
                    .and_then(|v| v.get("id").and_then(Value::as_u64))
                    && let Some(pending) = self.waiting.remove(&id)
                {
                    let _ = pending.reply.send(Err(ClientError::Json(error)));
                }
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
                Err(error) => {
                    log::warn!("the push {name} did not read: {error}");
                    self.shared.hand(Arrival::Gap);
                }
            }
            return;
        }
        let Some(pending) = frame.id.and_then(|id| self.waiting.remove(&id)) else {
            return;
        };
        let answer = match frame.error {
            Some(error) => Err(ClientError::Rpc(error.message)),
            None => Ok(Answered {
                result: frame.result.map_or("null", RawValue::get).to_string(),
                at: pending.at,
            }),
        };
        let _ = pending.reply.send(answer);
    }

    /// Expires every pending RPC whose deadline has passed. Returns how many expired.
    fn expire_pending(&mut self, now: Instant) -> usize {
        let expired: Vec<u64> = self
            .waiting
            .iter()
            .filter_map(|(&id, pending)| (pending.deadline <= now).then_some(id))
            .collect();
        let count = expired.len();
        for id in expired {
            if let Some(pending) = self.waiting.remove(&id) {
                log::warn!(
                    id,
                    method:% = pending.method;
                    "Patchwork RPC timed out waiting for response"
                );
                let _ = pending
                    .reply
                    .send(Err(ClientError::Timeout(pending.method)));
            }
        }
        count
    }

    /// Shortest remaining duration until any pending RPC expires.
    fn next_deadline(&self, now: Instant) -> Option<Duration> {
        self.waiting
            .values()
            .map(|pending| pending.deadline.saturating_duration_since(now))
            .min()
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
    // A liveness probe waiting for its pong, and when it gives up.
    let mut probe: Option<(Instant, Sender<Result<(), ClientError>>)> = None;
    // What came with the handshake is read already, and the socket will not say it is there.
    let mut unread = true;
    let how = loop {
        let mut wrote = false;
        loop {
            match calls.try_recv() {
                Ok(Call::Request {
                    method,
                    params,
                    reply,
                }) => {
                    let id = next_id;
                    next_id += 1;
                    let deadline = Instant::now() + request_timeout(&method);
                    match socket.write(Message::text(request(id, &method, &params))) {
                        Ok(()) => {
                            taking.waiting.insert(
                                id,
                                PendingRequest {
                                    method,
                                    at: taking.at,
                                    deadline,
                                    reply,
                                },
                            );
                            wrote = true;
                        }
                        Err(e) => {
                            let _ = reply.send(Err(e.into()));
                        }
                    }
                }
                Ok(Call::Probe { reply }) => {
                    if probe.is_some() {
                        let _ = reply.send(Err(ClientError::Closed(None)));
                        continue;
                    }
                    match socket.write(Message::Ping(Bytes::from_static(b"patchwork-probe"))) {
                        Ok(()) => {
                            probe = Some((Instant::now() + PROBE_TIMEOUT, reply));
                            wrote = true;
                        }
                        Err(e) => {
                            let _ = reply.send(Err(e.into()));
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if let Some((_, reply)) = probe.take() {
                        let _ = reply.send(Err(ClientError::Closed(None)));
                    }
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Ended::Lost;
                }
            }
        }
        if wrote && socket.flush().is_err() {
            break Ended::Lost;
        }
        let now = Instant::now();
        if taking.expire_pending(now) > 0 && probe.is_none() && !asked {
            // Verify socket liveness after an RPC deadline expires without killing live sockets.
            if let Err(error) = socket.send(Message::Ping(Bytes::new())) {
                log::info!("the Patchwork connection closed: {error}");
                break Ended::Lost;
            }
            asked = true;
            heard = now;
        }
        let allowed = if asked { SILENT } else { QUIET };
        let quiet_left = (heard + allowed).saturating_duration_since(now);
        let probe_left = probe
            .as_ref()
            .map(|(deadline, _)| deadline.saturating_duration_since(now));
        let request_left = taking.next_deadline(now);
        let left = [Some(quiet_left), probe_left, request_left]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or(quiet_left);
        if left.is_zero() {
            if probe_left.is_some_and(|d| d.is_zero())
                && let Some((_, reply)) = probe.take()
            {
                log::info!("the Patchwork did not answer a liveness probe");
                let _ = reply.send(Err(ClientError::Closed(None)));
                break Ended::Lost;
            }
            if request_left.is_some_and(|d| d.is_zero()) {
                continue;
            }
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
            Message::Pong(_) => {
                if let Some((_, reply)) = probe.take() {
                    let _ = reply.send(Ok(()));
                }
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
    for (_, pending) in taking.waiting.drain() {
        let _ = pending.reply.send(Err(ClientError::Closed(None)));
    }
    if let Some((_, reply)) = probe.take() {
        let _ = reply.send(Err(ClientError::Closed(None)));
    }
    how
}

/// A call's frame as the text sent.
fn request(id: u64, method: &str, params: &str) -> String {
    // A method's name is a JSON string once quoted; names with a quote or a backslash in them
    // are written escaped.
    let method = serde_json::to_string(method).unwrap_or_else(|_| "\"\"".into());
    let params = if params.is_empty() { "{}" } else { params };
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
