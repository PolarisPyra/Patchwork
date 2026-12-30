use std::io::{self, Write};
use std::net::TcpStream;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

use crate::platform::Locked;
use patchwork_protocol::Features;
use patchwork_socket::Waiter;
use serde_json::Value;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Bytes, Message, Utf8Bytes, WebSocket};

use super::answers::{
    InFlight, answer_frame, answer_text, failure, frame_text, is_concurrent_read, try_acquire_slot,
};
use super::{
    CLOSE_POLL, CLOSE_WAIT, Live, MAX_MESSAGE, Outgoing, QUIET, SILENT, Shared, Socket, GOING_AWAY,
    SERVER_ERROR, UNAUTHORIZED,
};
use crate::server::http;
use crate::server::rpc;

/// Takes the socket out of the open ones when its thread ends.
struct Registered<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        self.shared.sockets.locked().remove(&self.id);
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
    let (out, outgoing) = mpsc::channel();
    let reply_out = out.clone();
    let reply_waker = waiter.waker();
    let in_flight = Arc::new(AtomicUsize::new(0));
    // Commands run in order on a worker of their own, so this thread keeps writing pushes
    // while a slow one (starting an agent turn) runs. Reads that can overlap stay concurrent.
    let (command_tx, command_rx) = mpsc::channel::<Value>();
    let command_live = Arc::clone(live);
    let command_caller = caller.clone();
    let command_out = out.clone();
    let command_waker = waiter.waker();
    let command_tx = std::thread::Builder::new()
        .name("server-commands".into())
        .spawn(move || {
            while let Ok(frame) = command_rx.recv() {
                let reply = answer_frame(&command_live, &command_caller, peer_caps, &frame);
                if command_out
                    .send(Outgoing::Text(Utf8Bytes::from(reply)))
                    .is_ok()
                {
                    command_waker.wake();
                }
            }
        })
        .ok()
        .map(|_| command_tx);
    let id = live.shared.next_socket.fetch_add(1, Ordering::SeqCst);
    live.shared.sockets.locked().insert(
        id,
        Socket {
            device: caller.device().map(String::from),
            out,
            waker: waiter.waker(),
            deltas: peer_caps.is_some_and(|caps| caps.has_feature(Features::DELTAS)),
            approval_sync: peer_caps.is_some_and(|caps| caps.has_feature(Features::APPROVAL_SYNC)),
        },
    );
    let _registered = Registered {
        shared: &live.shared,
        id,
    };
    // When the client last said anything, or was last asked whether it is there.
    let mut heard = Instant::now();
    let mut asked = false;
    // What came with the handshake is read before the first wait, which only sees what comes
    // after it.
    let mut readable = true;
    loop {
        let mut wrote = false;
        loop {
            match outgoing.try_recv() {
                Ok(Outgoing::Text(text)) => {
                    if ws.write(Message::Text(text)).is_err() {
                        return;
                    }
                    wrote = true;
                }
                Ok(Outgoing::Close(code, reason)) => {
                    close(&mut ws, code, reason);
                    return;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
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
            let Ok(mut frame) = serde_json::from_str::<Value>(&text) else {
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
            if is_concurrent_read(method) && try_acquire_slot(&in_flight) {
                let worker_live = Arc::clone(live);
                let worker_caller = caller.clone();
                let reply_out = reply_out.clone();
                let reply_waker = reply_waker.clone();
                let active = Arc::clone(&in_flight);
                let spawned =
                    std::thread::Builder::new()
                        .name("server-rpc".into())
                        .spawn(move || {
                            let _counted = InFlight(active);
                            let reply =
                                answer_frame(&worker_live, &worker_caller, peer_caps, &frame);
                            if reply_out
                                .send(Outgoing::Text(Utf8Bytes::from(reply)))
                                .is_ok()
                            {
                                reply_waker.wake();
                            }
                        });
                if spawned.is_ok() {
                    continue;
                }
                in_flight.fetch_sub(1, Ordering::SeqCst);
                let reply = answer_text(live, &caller, peer_caps, &text);
                if ws.write(Message::text(reply)).is_err() {
                    return;
                }
                inline_wrote = true;
                continue;
            }
            if !is_concurrent_read(method)
                && let Some(tx) = &command_tx
            {
                match tx.send(frame) {
                    Ok(()) => continue,
                    Err(mpsc::SendError(recovered)) => frame = recovered,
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
