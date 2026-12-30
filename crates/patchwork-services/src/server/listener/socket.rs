use std::collections::VecDeque;
use std::io::{self, Write};
use std::net::TcpStream;
use std::ops::ControlFlow;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::platform::Locked;
use patchwork_protocol::chats::SubscribeChatParams;
use patchwork_protocol::frames::Answer;
use patchwork_protocol::methods::SubscribeChat;
use patchwork_protocol::{Capabilities, Features, Method as _};
use patchwork_socket::Waiter;
use serde_json::Value;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Bytes, Message, Utf8Bytes, WebSocket};

use super::answers::{
    answer_frame, failure, frame_text, is_concurrent_read, is_priority_read, params_of,
};
use super::{
    CLOSE_POLL, CLOSE_WAIT, GOING_AWAY, Live, MAX_IN_FLIGHT, MAX_MESSAGE, MAX_QUEUED_COMMANDS,
    MAX_QUEUED_READS, OutgoingQueue, QUIET, SERVER_ERROR, SILENT, Shared, Socket, UNAUTHORIZED,
};
use crate::server::http;
use crate::server::rpc::{self, Caller};

/// Takes the socket out of the open ones and tears down its queues when its thread ends.
struct Registered<'a> {
    shared: &'a Shared,
    id: u64,
    out: Arc<OutgoingQueue>,
    reads: Arc<ReadPool>,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        self.shared.sockets.locked().remove(&self.id);
        self.out.disconnect();
        self.reads.close();
    }
}

/// Bounded per-socket read queue drained by up to `MAX_IN_FLIGHT` on-demand worker threads, so
/// excess reads never fall back to running synchronously on the WebSocket loop thread.
#[derive(Default)]
struct ReadPool {
    state: Mutex<ReadPoolState>,
}

#[derive(Default)]
struct ReadPoolState {
    high: VecDeque<Value>,
    normal: VecDeque<Value>,
    workers: usize,
    closed: bool,
}

impl ReadPoolState {
    fn pop(&mut self) -> Option<Value> {
        self.high.pop_front().or_else(|| self.normal.pop_front())
    }

    fn queued(&self) -> usize {
        self.high.len() + self.normal.len()
    }
}

impl ReadPool {
    /// Queues `frame` for off-thread execution. Returns `false` if the socket is closing or the
    /// read queue is already full (so the caller can immediately return a retryable busy error).
    fn enqueue(
        self: &Arc<Self>,
        frame: Value,
        priority: bool,
        live: &Arc<Live>,
        caller: &Caller,
        peer_caps: Option<Capabilities>,
        out: &Arc<OutgoingQueue>,
    ) -> bool {
        let spawn = {
            let mut state = self.state.locked();
            if state.closed || state.queued() >= MAX_QUEUED_READS {
                return false;
            }
            if priority {
                state.high.push_back(frame);
            } else {
                state.normal.push_back(frame);
            }
            if state.workers < MAX_IN_FLIGHT {
                state.workers += 1;
                true
            } else {
                false
            }
        };
        if spawn {
            let pool = Arc::clone(self);
            let live = Arc::clone(live);
            let caller = caller.clone();
            let out = Arc::clone(out);
            let started = std::thread::Builder::new()
                .name("server-rpc".into())
                .spawn(move || pool.worker(&live, &caller, peer_caps, &out));
            if started.is_err() {
                let mut state = self.state.locked();
                state.workers = state.workers.saturating_sub(1);
                // If no other worker is running to drain the queued item, drop it and let the
                // caller receive a retryable busy response.
                if state.workers == 0 {
                    if priority {
                        state.high.pop_back();
                    } else {
                        state.normal.pop_back();
                    }
                    return false;
                }
            }
        }
        true
    }

    fn worker(
        &self,
        live: &Arc<Live>,
        caller: &Caller,
        peer_caps: Option<Capabilities>,
        out: &Arc<OutgoingQueue>,
    ) {
        loop {
            let next = {
                let mut state = self.state.locked();
                if state.closed {
                    state.workers = state.workers.saturating_sub(1);
                    return;
                }
                let Some(frame) = state.pop() else {
                    state.workers = state.workers.saturating_sub(1);
                    return;
                };
                frame
            };
            let reply = answer_frame(live, caller, peer_caps, &next);
            let _ = out.push_text(Utf8Bytes::from(reply));
        }
    }

    fn close(&self) {
        let mut state = self.state.locked();
        state.closed = true;
        state.high.clear();
        state.normal.clear();
    }
}

/// Serves a WebSocket: requests in, answers and pushes out, until either side closes it.
pub(super) fn websocket(live: &Arc<Live>, mut stream: TcpStream, request: http::Request) {
    let Some(key) = request.header("sec-websocket-key") else {
        http::respond(&mut stream, 400, "Bad Request", &[], b"");
        return;
    };
    let accept = tungstenite::handshake::derive_accept_key(key.as_bytes());
    let handshake = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    );
    if stream.write_all(handshake.as_bytes()).is_err() {
        return;
    }
    // The thread sleeps on the waiter, and reads only what is there.
    let _ = stream.set_read_timeout(None);
    let mut waiter = match Waiter::new(&stream) {
        Ok(waiter) => waiter,
        Err(e) => {
            log::warn!(error:% = e; "the server could not wait on a socket: {{error}}");
            return;
        }
    };
    let peer_caps = request.capabilities();
    let local_ip = stream.local_addr().ok().map(|addr| addr.ip());
    let caller = live.backend.upgrade().map_or(Err(GOING_AWAY), |backend| {
        let resolved_network = live.resolve_request_network(&backend, local_ip, &request);
        rpc::caller(
            live,
            backend.store(),
            request.token(),
            peer_caps,
            resolved_network
                .as_ref()
                .map(|(n, u)| (n.as_str(), u.as_str())),
        )
        .map_err(|_logged| SERVER_ERROR)
    });
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let mut ws = WebSocket::from_partially_read(stream, request.rest, Role::Server, Some(config));
    // Accept and then close with 4401 so clients see why the connection was rejected.
    let caller = match caller {
        Ok(Some(caller)) => caller,
        Ok(None) => {
            close(&mut ws, UNAUTHORIZED, "Unauthorized");
            return;
        }
        Err(code) => {
            close(&mut ws, code, "Try again");
            return;
        }
    };
    let out = Arc::new(OutgoingQueue::new(waiter.waker()));
    let reads = Arc::new(ReadPool::default());
    // Commands run in order on a worker of their own, so this thread keeps writing pushes
    // while a slow one (starting an agent turn) runs. Reads that can overlap stay concurrent.
    let (command_tx, command_rx) = mpsc::sync_channel::<Value>(MAX_QUEUED_COMMANDS);
    let command_live = Arc::clone(live);
    let command_caller = caller.clone();
    let command_out = Arc::clone(&out);
    let command_tx = std::thread::Builder::new()
        .name("server-commands".into())
        .spawn(move || {
            while let Ok(frame) = command_rx.recv() {
                let reply = answer_frame(&command_live, &command_caller, peer_caps, &frame);
                let _ = command_out.push_text(Utf8Bytes::from(reply));
            }
        })
        .ok()
        .map(|_| command_tx);
    let id = live.shared.next_socket.fetch_add(1, Ordering::SeqCst);
    live.shared.sockets.locked().insert(
        id,
        Socket {
            device: caller.device().map(String::from),
            out: Arc::clone(&out),
            deltas: peer_caps.is_some_and(|caps| caps.has_feature(Features::DELTAS)),
            approval_sync: peer_caps.is_some_and(|caps| caps.has_feature(Features::APPROVAL_SYNC)),
            chat_subscriptions: peer_caps
                .is_some_and(|caps| caps.has_feature(Features::CHAT_SUBSCRIPTIONS)),
            subscribed_chat: None,
            seq: 0,
        },
    );
    let _registered = Registered {
        shared: &live.shared,
        id,
        out: Arc::clone(&out),
        reads: Arc::clone(&reads),
    };
    // When the client last said anything, or was last asked whether it is there.
    let mut heard = Instant::now();
    let mut asked = false;
    // What came with the handshake is read before the first wait, which only sees what comes
    // after it.
    let mut readable = true;
    loop {
        let (frames, close_frame) = out.drain();
        let mut wrote = false;
        for text in frames {
            if ws.write(Message::Text(text)).is_err() {
                return;
            }
            wrote = true;
        }
        if let Some((code, reason)) = close_frame {
            if wrote {
                let _ = ws.flush();
            }
            close(&mut ws, code, reason);
            return;
        }
        // Everything handed over goes out in one write.
        if wrote && ws.flush().is_err() {
            return;
        }
        if !readable {
            let allowed = if asked { SILENT } else { QUIET };
            let left = (heard + allowed).saturating_duration_since(Instant::now());
            if left.is_zero() {
                if asked || ws.send(Message::Ping(Bytes::new())).is_err() {
                    return;
                }
                asked = true;
                heard = Instant::now();
                continue;
            }
            match waiter.wait(Some(left)) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(_) => return,
            }
        }
        readable = false;
        let mut requests = Vec::new();
        let mut closing = false;
        let read = waiter.read_ready(&mut ws, |message| match message {
            Message::Text(text) => {
                requests.push(text);
                ControlFlow::Continue(())
            }
            Message::Close(_) => {
                closing = true;
                ControlFlow::Break(())
            }
            _ => ControlFlow::Continue(()),
        });
        heard = Instant::now();
        asked = false;
        let mut inline_wrote = false;
        for text in requests {
            let Ok(frame) = serde_json::from_str::<Value>(&text) else {
                if ws
                    .write(Message::text(frame_text(&failure(Value::Null, "Not JSON"))))
                    .is_err()
                {
                    return;
                }
                inline_wrote = true;
                continue;
            };
            let method = frame["method"].as_str().unwrap_or_default();
            if method == SubscribeChat::NAME {
                let req_id = frame.get("id").cloned().unwrap_or(Value::Null);
                let reply = match serde_json::from_value::<SubscribeChatParams>(params_of(&frame)) {
                    Ok(params) => {
                        live.shared.set_subscribed_chat(id, params.chat_id);
                        frame_text(&Answer {
                            id: req_id,
                            result: Value::Null,
                        })
                    }
                    Err(err) => frame_text(&failure(req_id, &err.to_string())),
                };
                if ws.write(Message::text(reply)).is_err() {
                    return;
                }
                inline_wrote = true;
                continue;
            }
            if is_concurrent_read(method) {
                let priority = is_priority_read(method);
                let id = frame.get("id").cloned().unwrap_or(Value::Null);
                if reads.enqueue(frame, priority, live, &caller, peer_caps, &out) {
                    continue;
                }
                let busy = frame_text(&failure(id, "Server busy; retry shortly"));
                if ws.write(Message::text(busy)).is_err() {
                    return;
                }
                inline_wrote = true;
                continue;
            }
            if let Some(tx) = &command_tx {
                let id = frame.get("id").cloned().unwrap_or(Value::Null);
                match tx.try_send(frame) {
                    Ok(()) => continue,
                    Err(TrySendError::Full(_)) => {
                        let busy = frame_text(&failure(id, "Server busy; retry shortly"));
                        if ws.write(Message::text(busy)).is_err() {
                            return;
                        }
                        inline_wrote = true;
                        continue;
                    }
                    Err(TrySendError::Disconnected(recovered)) => {
                        let reply = answer_frame(live, &caller, peer_caps, &recovered);
                        if ws.write(Message::text(reply)).is_err() {
                            return;
                        }
                        inline_wrote = true;
                        continue;
                    }
                }
            }
            let reply = answer_frame(live, &caller, peer_caps, &frame);
            if ws.write(Message::text(reply)).is_err() {
                return;
            }
            inline_wrote = true;
        }
        if inline_wrote && ws.flush().is_err() {
            return;
        }
        if closing {
            // Reading on sends the close back and ends with the connection closed.
            drain(&mut ws);
            return;
        }
        if read.is_err() {
            return;
        }
    }
}

/// Whether a read only ran out of time, rather than failing.
fn waited(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// Closes a socket with `code` and waits briefly for the client to answer.
fn close(ws: &mut WebSocket<TcpStream>, code: u16, reason: &'static str) {
    let _ = ws.close(Some(CloseFrame {
        code: CloseCode::from(code),
        reason: Utf8Bytes::from_static(reason),
    }));
    drain(ws);
}

/// Reads until the socket is closed or `CLOSE_WAIT` passes, which sends what is still queued.
fn drain(ws: &mut WebSocket<TcpStream>) {
    let _ = ws.get_ref().set_read_timeout(Some(CLOSE_POLL));
    let deadline = Instant::now() + CLOSE_WAIT;
    while Instant::now() < deadline {
        match ws.read() {
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if waited(&e) => {}
            Err(_) => return,
        }
    }
}
