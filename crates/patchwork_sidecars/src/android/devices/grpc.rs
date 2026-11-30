//! The part of the emulator's gRPC interface the screen view uses: the messages, written out by
//! hand from `emulator/lib/emulator_controller.proto` in the SDK, and the calls.
//!
//! Only the fields used are declared; protobuf skips the others. Every call carries the token the
//! emulator wrote in its discovery file.
//!
//! The calls go over HTTP/2 with [`h2`] directly. A gRPC call is a POST to `/{service}/{method}`
//! whose bodies are runs of messages, each after a compression flag byte and its length as four
//! big-endian bytes, and whose answer ends with a `grpc-status` trailer.

// Rust guideline compliant 2026-10-09

use std::fmt;
use std::future::poll_fn;

use bytes::{Buf, BufMut, Bytes, BytesMut};
use futures::{FutureExt, Stream, StreamExt};
use h2::client::{ResponseFuture, SendRequest};
use h2::{RecvStream, SendStream};
use http::header::{AUTHORIZATION, CONTENT_TYPE, TE};
use http::{HeaderMap, Request, Response, StatusCode};
use prost::Message;

/// The address the emulator serves gRPC on.
const HOST: &str = "127.0.0.1";

/// The path every method of the emulator's controller is under.
const SERVICE: &str = "/android.emulation.control.EmulatorController/";

/// The bytes before each message: a compression flag and the message's length.
const PREFIX: usize = 5;

/// The largest message taken, well above a full-size frame of the largest emulator screens.
const MAX_MESSAGE: usize = 64 << 20;

/// How far the emulator may send ahead on one call: a few frames of a screen in the panel.
const STREAM_WINDOW: u32 = 8 << 20;

/// How far the emulator may send ahead on all calls together.
const CONNECTION_WINDOW: u32 = 16 << 20;

/// The largest HTTP/2 frame the emulator may send, so a screen frame comes in few pieces.
const MAX_FRAME: u32 = 1 << 20;

/// `ImageFormat.format` for raw pixels, four bytes each.
pub(crate) const RGBA8888: i32 = 1;

/// `KeyboardEvent.eventType` for a key pressed and released.
pub(crate) const KEYPRESS: i32 = 2;

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct ImageFormat {
    #[prost(int32, tag = "1")]
    pub format: i32,
    #[prost(uint32, tag = "3")]
    pub width: u32,
    #[prost(uint32, tag = "4")]
    pub height: u32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct Image {
    #[prost(message, optional, tag = "1")]
    pub format: Option<ImageFormat>,
    #[prost(bytes = "vec", tag = "4")]
    pub image: Vec<u8>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct KeyboardEvent {
    #[prost(int32, tag = "2")]
    pub event_type: i32,
    #[prost(string, tag = "4")]
    pub key: String,
    #[prost(string, tag = "5")]
    pub text: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct MouseEvent {
    #[prost(int32, tag = "1")]
    pub x: i32,
    #[prost(int32, tag = "2")]
    pub y: i32,
    #[prost(int32, tag = "3")]
    pub buttons: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct InputEvent {
    #[prost(oneof = "Event", tags = "1, 3")]
    pub event: Option<Event>,
}

#[derive(Clone, PartialEq, prost::Oneof)]
pub(crate) enum Event {
    #[prost(message, tag = "1")]
    Key(KeyboardEvent),
    #[prost(message, tag = "3")]
    Mouse(MouseEvent),
}

/// Why a call to the emulator failed.
#[derive(Debug)]
pub(crate) struct Error(String);

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<h2::Error> for Error {
    fn from(e: h2::Error) -> Self {
        Self(e.to_string())
    }
}

/// A connection to one emulator's gRPC server.
#[derive(Clone)]
pub(crate) struct Client {
    send: SendRequest<Bytes>,
    port: u16,
    token: String,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The token stays out of logs.
        f.debug_struct("Client")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Connects to the emulator serving gRPC on `port`, calling it with `token`.
    ///
    /// The connection is driven on the current Tokio runtime until the last copy of the client
    /// and every call it started are dropped.
    ///
    /// # Errors
    ///
    /// When the emulator can't be reached or doesn't speak HTTP/2.
    pub(crate) async fn connect(port: u16, token: String) -> Result<Self, Error> {
        let tcp = tokio::net::TcpStream::connect((HOST, port))
            .await
            .map_err(|e| Error(e.to_string()))?;
        // Input events are small and should go at once.
        if let Err(e) = tcp.set_nodelay(true) {
            log::debug!(error:% = e; "the emulator's socket kept delaying small writes: {{error}}");
        }
        let (send, connection) = h2::client::Builder::new()
            .initial_window_size(STREAM_WINDOW)
            .initial_connection_window_size(CONNECTION_WINDOW)
            .max_frame_size(MAX_FRAME)
            .handshake::<_, Bytes>(tcp)
            .await?;
        tokio::spawn(async move {
            if let Err(e) = connection.await {
                log::debug!(error:% = e; "the emulator's connection ended: {{error}}");
            }
        });
        Ok(Self { send, port, token })
    }

    /// Starts a call to `method`, its body left open for the messages.
    async fn call(&self, method: &str) -> Result<(ResponseFuture, SendStream<Bytes>), Error> {
        let request = Request::post(format!("http://{HOST}:{}{SERVICE}{method}", self.port))
            .header(CONTENT_TYPE, "application/grpc")
            .header(TE, "trailers")
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .body(())
            .map_err(|e| Error(format!("couldn't call {method}: {e}")))?;
        let mut send = self.send.clone().ready().await?;
        Ok(send.send_request(request, false)?)
    }

    /// Frames of the screen as the emulator draws them, scaled to fit `format`.
    ///
    /// # Errors
    ///
    /// When the connection is gone or the emulator refuses the call.
    pub(crate) async fn screenshots(&mut self, format: ImageFormat) -> Result<Screenshots, Error> {
        let (response, mut request) = self.call("streamScreenshot").await?;
        send(&mut request, frame(&format)?, true).await?;
        let (parts, body) = response.await?.into_parts();
        let ended = answered(parts.status, &parts.headers)?;
        Ok(Screenshots {
            body,
            frames: Frames::default(),
            ended,
        })
    }

    /// Sends every event of `events` in order, until it ends or the emulator goes.
    ///
    /// # Errors
    ///
    /// When the connection is gone, or the emulator refuses the call or ends it with an error.
    pub(crate) async fn input(
        &mut self,
        events: impl Stream<Item = InputEvent> + Send + 'static,
    ) -> Result<(), Error> {
        let (response, mut request) = self.call("streamInputEvent").await?;
        let mut events = std::pin::pin!(events.fuse());
        let mut response = response.fuse();
        loop {
            futures::select! {
                event = events.next() => {
                    if let Some(event) = event {
                        send(&mut request, frame(&event)?, false).await?;
                    } else {
                        send(&mut request, Bytes::new(), true).await?;
                        break;
                    }
                }
                // The emulator answers before the events end only when it refuses them.
                answer = response => return finish(answer?).await,
            }
        }
        finish(response.await?).await
    }
}

/// The frames of a screen the emulator is streaming.
#[derive(Debug)]
pub(crate) struct Screenshots {
    body: RecvStream,
    frames: Frames,
    ended: bool,
}

impl Screenshots {
    /// The next frame, or `None` once the emulator has ended the stream.
    ///
    /// Dropping the future before it finishes loses nothing: what has arrived is kept for the
    /// next call.
    ///
    /// # Errors
    ///
    /// When the connection breaks, a message can't be read, or the emulator ends the stream with
    /// an error.
    pub(crate) async fn message(&mut self) -> Result<Option<Image>, Error> {
        loop {
            if let Some(image) = self.frames.next()? {
                return Ok(Some(image));
            }
            if self.ended {
                return Ok(None);
            }
            if let Some(chunk) = self.body.data().await {
                let chunk = chunk?;
                // Lets the emulator send as much again.
                let _ = self.body.flow_control().release_capacity(chunk.len());
                self.frames.push(&chunk);
            } else {
                ended(self.body.trailers().await?.as_ref())?;
                if !self.frames.is_empty() {
                    return Err(Error::new("the emulator ended in the middle of a frame"));
                }
                self.ended = true;
            }
        }
    }
}

/// Messages read from a body that arrives in pieces.
#[derive(Debug, Default)]
struct Frames {
    buffer: BytesMut,
}

impl Frames {
    /// Adds a piece of the body.
    fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
    }

    /// Whether nothing is waiting to be read.
    fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// The next whole message, or `None` while it has not all arrived.
    fn next<M: Message + Default>(&mut self) -> Result<Option<M>, Error> {
        let Some(&[compressed, a, b, c, d]) = self.buffer.first_chunk::<PREFIX>() else {
            return Ok(None);
        };
        if compressed != 0 {
            return Err(Error::new("the emulator sent a compressed message"));
        }
        let length = u32::from_be_bytes([a, b, c, d]) as usize;
        if length > MAX_MESSAGE {
            return Err(Error(format!(
                "the emulator sent a message of {length} bytes"
            )));
        }
        if self.buffer.len() < PREFIX + length {
            self.buffer.reserve(PREFIX + length - self.buffer.len());
            return Ok(None);
        }
        let mut message = self.buffer.split_to(PREFIX + length);
        message.advance(PREFIX);
        M::decode(message.freeze()).map(Some).map_err(|e| {
            Error(format!(
                "the emulator sent a message that can't be read: {e}"
            ))
        })
    }
}

/// `message` as it goes in a body: its flag, its length and its bytes.
fn frame(message: &impl Message) -> Result<Bytes, Error> {
    let length = message.encoded_len();
    let prefix = u32::try_from(length).map_err(|e| {
        Error(format!(
            "a message of {length} bytes is too long to send: {e}"
        ))
    })?;
    let mut buffer = BytesMut::with_capacity(PREFIX + length);
    buffer.put_u8(0);
    buffer.put_u32(prefix);
    message
        .encode(&mut buffer)
        .map_err(|e| Error(format!("couldn't write a message: {e}")))?;
    Ok(buffer.freeze())
}

/// Sends `data` as the emulator makes room for it, then ends the body if `end` is set.
async fn send(stream: &mut SendStream<Bytes>, mut data: Bytes, end: bool) -> Result<(), Error> {
    while !data.is_empty() {
        stream.reserve_capacity(data.len());
        let room = poll_fn(|cx| stream.poll_capacity(cx))
            .await
            .ok_or_else(|| Error::new("the emulator closed the call"))??;
        if room > 0 {
            stream.send_data(data.split_to(room.min(data.len())), false)?;
        }
    }
    if end {
        stream.send_data(Bytes::new(), true)?;
    }
    Ok(())
}

/// Reads the answer to a call that sends nothing back but its status.
async fn finish(response: Response<RecvStream>) -> Result<(), Error> {
    let (parts, mut body) = response.into_parts();
    if answered(parts.status, &parts.headers)? {
        return Ok(());
    }
    while let Some(chunk) = body.data().await {
        let _ = body.flow_control().release_capacity(chunk?.len());
    }
    ended(body.trailers().await?.as_ref())
}

/// Checks the headers that answer a call, and returns whether they already end it.
///
/// A call refused at once is answered with its status in the headers and no body.
fn answered(status: StatusCode, headers: &HeaderMap) -> Result<bool, Error> {
    if status != StatusCode::OK {
        return Err(Error(format!("the emulator answered with HTTP {status}")));
    }
    if headers.contains_key("grpc-status") {
        ended(Some(headers))?;
        return Ok(true);
    }
    Ok(false)
}

/// The outcome the trailers of a call give.
fn ended(trailers: Option<&HeaderMap>) -> Result<(), Error> {
    let Some(code) = trailers.and_then(|trailers| trailers.get("grpc-status")) else {
        return Err(Error::new("the emulator ended the call without a status"));
    };
    let code = code.to_str().unwrap_or_default();
    if code == "0" {
        return Ok(());
    }
    let message = trailers
        .and_then(|trailers| trailers.get("grpc-message"))
        .map(|message| unescape(message.as_bytes()))
        .unwrap_or_default();
    Err(Error(if message.is_empty() {
        format!("gRPC status {code}")
    } else {
        format!("{message} (gRPC status {code})")
    }))
}

/// A `grpc-message`, whose bytes outside printable ASCII are sent as `%XX`.
fn unescape(value: &[u8]) -> String {
    let mut out = Vec::with_capacity(value.len());
    let mut rest = value;
    while let Some((&byte, after)) = rest.split_first() {
        let escaped = after
            .first_chunk::<2>()
            .filter(|_| byte == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(decoded) = escaped {
            out.push(decoded);
            rest = &after[2..];
        } else {
            out.push(byte);
            rest = after;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
    }

    /// A listener for a test server, and the port it is on.
    async fn listener() -> (TcpListener, u16) {
        let listener = TcpListener::bind((HOST, 0)).await.expect("a port");
        let port = listener.local_addr().expect("an address").port();
        (listener, port)
    }

    /// Accepts the one call a test makes, and keeps the connection going for it.
    async fn accept(
        listener: TcpListener,
    ) -> (Request<RecvStream>, h2::server::SendResponse<Bytes>) {
        let (tcp, _) = listener.accept().await.expect("a connection");
        let mut connection = h2::server::handshake(tcp).await.expect("a handshake");
        let call = connection
            .accept()
            .await
            .expect("a call")
            .expect("a good call");
        tokio::spawn(async move { while connection.accept().await.is_some() {} });
        call
    }

    /// Every message in `body`.
    async fn read_all<M: Message + Default>(mut body: RecvStream) -> Vec<M> {
        let mut frames = Frames::default();
        while let Some(chunk) = body.data().await {
            let chunk = chunk.expect("a piece of the body");
            let _ = body.flow_control().release_capacity(chunk.len());
            frames.push(&chunk);
        }
        let mut messages = Vec::new();
        while let Some(message) = frames.next().expect("a message") {
            messages.push(message);
        }
        assert!(frames.is_empty());
        messages
    }

    fn status(code: &str, message: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("grpc-status", code.parse().expect("a status"));
        if let Some(message) = message {
            headers.insert("grpc-message", message.parse().expect("a message"));
        }
        headers
    }

    fn grpc_ok(end: bool) -> Response<()> {
        let mut response = Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, "application/grpc");
        if end {
            response = response.header("grpc-status", "0");
        }
        response.body(()).expect("a response")
    }

    #[test]
    fn screenshots_come_in_order_until_the_status() {
        let size = ImageFormat {
            format: RGBA8888,
            width: 2,
            height: 1,
        };
        let first = Image {
            format: Some(size.clone()),
            image: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        let second = Image {
            format: None,
            image: vec![9; 300],
        };
        let sent = (first.clone(), second.clone());
        runtime().block_on(async move {
            let (listener, port) = listener().await;
            let server = tokio::spawn(async move {
                let (request, mut respond) = accept(listener).await;
                let path = request.uri().path().to_owned();
                let headers = request.headers().clone();
                let asked: Vec<ImageFormat> = read_all(request.into_body()).await;
                let mut body = respond
                    .send_response(grpc_ok(false), false)
                    .expect("headers");
                body.send_data(frame(&sent.0).expect("a frame"), false)
                    .expect("data");
                // The second message comes split across two pieces.
                let mut second = frame(&sent.1).expect("a frame");
                let head = second.split_to(7);
                body.send_data(head, false).expect("data");
                body.send_data(second, false).expect("data");
                body.send_trailers(status("0", None)).expect("trailers");
                (path, headers, asked)
            });
            let mut client = Client::connect(port, "secret".to_owned())
                .await
                .expect("a client");
            let mut frames = client.screenshots(size.clone()).await.expect("a stream");
            assert_eq!(frames.message().await.expect("a frame"), Some(first));
            assert_eq!(frames.message().await.expect("a frame"), Some(second));
            assert_eq!(frames.message().await.expect("the end"), None);
            let (path, headers, asked) = server.await.expect("the server");
            assert_eq!(
                path,
                "/android.emulation.control.EmulatorController/streamScreenshot"
            );
            assert_eq!(headers[AUTHORIZATION], "Bearer secret");
            assert_eq!(headers[CONTENT_TYPE], "application/grpc");
            assert_eq!(headers[TE], "trailers");
            assert_eq!(asked, vec![size]);
        });
    }

    #[test]
    fn a_refused_call_says_why() {
        runtime().block_on(async {
            let (listener, port) = listener().await;
            tokio::spawn(async move {
                let (_request, mut respond) = accept(listener).await;
                let mut response = grpc_ok(false);
                *response.headers_mut() = status("16", Some("bad%20token"));
                respond.send_response(response, true).expect("headers");
                // Holds the connection open until the client has read the answer.
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            });
            let mut client = Client::connect(port, "wrong".to_owned())
                .await
                .expect("a client");
            let error = client
                .screenshots(ImageFormat::default())
                .await
                .expect_err("a refusal");
            assert_eq!(error.to_string(), "bad token (gRPC status 16)");
        });
    }

    #[test]
    fn input_events_arrive_in_order() {
        let key = InputEvent {
            event: Some(Event::Key(KeyboardEvent {
                event_type: KEYPRESS,
                key: "Enter".to_owned(),
                text: String::new(),
            })),
        };
        let touch = InputEvent {
            event: Some(Event::Mouse(MouseEvent {
                x: 10,
                y: 20,
                buttons: 1,
            })),
        };
        let events = vec![key, touch];
        let sent = events.clone();
        runtime().block_on(async move {
            let (listener, port) = listener().await;
            let server = tokio::spawn(async move {
                let (request, mut respond) = accept(listener).await;
                let path = request.uri().path().to_owned();
                let got: Vec<InputEvent> = read_all(request.into_body()).await;
                respond
                    .send_response(grpc_ok(true), true)
                    .expect("the answer");
                (path, got)
            });
            let mut client = Client::connect(port, "secret".to_owned())
                .await
                .expect("a client");
            client
                .input(futures::stream::iter(sent))
                .await
                .expect("the events sent");
            let (path, got) = server.await.expect("the server");
            assert_eq!(
                path,
                "/android.emulation.control.EmulatorController/streamInputEvent"
            );
            assert_eq!(got, events);
        });
    }

    #[test]
    fn a_message_waits_for_all_its_bytes() {
        let image = Image {
            format: None,
            image: vec![7; 40],
        };
        let bytes = frame(&image).expect("a frame");
        let mut frames = Frames::default();
        for byte in &bytes {
            assert_eq!(frames.next::<Image>().expect("no error"), None);
            frames.push(&[*byte]);
        }
        assert_eq!(frames.next::<Image>().expect("a message"), Some(image));
        assert!(frames.is_empty());
    }

    #[test]
    fn a_compressed_message_is_refused() {
        let mut frames = Frames::default();
        frames.push(&[1, 0, 0, 0, 0]);
        frames.next::<Image>().expect_err("a refusal");
    }

    #[test]
    fn an_oversized_message_is_refused() {
        let mut frames = Frames::default();
        frames.push(&[0, 0xff, 0xff, 0xff, 0xff]);
        frames.next::<Image>().expect_err("a refusal");
    }

    #[test]
    fn status_messages_are_unescaped() {
        assert_eq!(unescape(b"no%20such%20%E2%9C%93"), "no such \u{2713}");
        assert_eq!(unescape(b"100%"), "100%");
        assert_eq!(unescape(b"%zz"), "%zz");
    }
}
