use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use patchwork_protocol::Capabilities;
use patchwork_protocol::devices::DeviceAbout;
use patchwork_protocol::frames::{Answer, ErrorMessage, Health, Rejected};
use serde_json::Value;

use super::answers::{failure, params_of};
use super::socket::websocket;
use super::{Live, MAX_CONNECTIONS, REQUEST_TIMEOUT, WRITE_TIMEOUT};
use crate::core::Core;
use crate::server::http::{self, Bad, Refused};
use crate::server::now_ms;
use crate::server::pairing;
use crate::server::rpc::{self, CLAIM};

/// Counts a connection while it is served.
struct Counted<'a>(&'a AtomicUsize);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Takes connections for as long as the process runs.
pub(super) fn accept(live: &Arc<Live>, listener: &TcpListener) {
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(e) => {
                log::debug!(error:% = e; "the server could not take a connection: {{error}}");
                continue;
            }
        };
        if live.shared.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            live.shared.connections.fetch_sub(1, Ordering::SeqCst);
            log::warn!("the server is serving too many connections, so it closed a new one");
            continue;
        }
        let serving = Arc::clone(live);
        let spawned = std::thread::Builder::new()
            .name("server-connection".into())
            .spawn(move || {
                let _counted = Counted(&serving.shared.connections);
                serve(&serving, stream);
            });
        if let Err(e) = spawned {
            live.shared.connections.fetch_sub(1, Ordering::SeqCst);
            log::warn!(error:% = e; "the server could not serve a connection: {{error}}");
        }
    }
}

/// Answers the one request on `stream`.
fn serve(live: &Arc<Live>, mut stream: TcpStream) {
    // Without timeouts a client that stops partway keeps the thread.
    let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let _ = stream.set_nodelay(true);
    let request = match http::read_request(&mut stream) {
        Ok(request) => request,
        Err(Bad::Gone) => return,
        Err(Bad::Status(status, reason)) => {
            http::respond(&mut stream, status, reason, &[], b"");
            return;
        }
    };
    let Some(backend) = live.backend.upgrade() else {
        http::respond(&mut stream, 503, "Service Unavailable", &[], b"");
        return;
    };
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/health") => http::respond_json(
            &mut stream,
            200,
            &Health {
                ok: true,
                version: crate::platform::VERSION.to_string(),
                seq: live.shared.next_seq(),
                capabilities: Capabilities::current(),
            },
        ),
        ("POST", "/rpc") => rpc_over_http(live, &backend, &mut stream, &request),
        ("GET", "/ws") if request.is_upgrade() => {
            // The socket looks the backend up for each request, so it does not keep it alive.
            drop(backend);
            websocket(live, stream, request);
        }
        ("GET", "/pair") => http::respond(
            &mut stream,
            200,
            "OK",
            &http::PAGE_HEADERS,
            http::pair_form(request.param("code"), None).as_bytes(),
        ),
        ("POST", "/pair") => pair_over_form(live, &backend, &mut stream, &request),
        ("GET" | "HEAD", _) => web_file(live, &mut stream, &request),
        _ => http::respond(&mut stream, 405, "Method Not Allowed", &[], b""),
    }
}

/// One request over `POST /rpc`: 401 without a valid token, and otherwise 200 with the result or
/// the error.
fn rpc_over_http(
    live: &Live,
    backend: &Arc<Core>,
    stream: &mut TcpStream,
    request: &http::Request,
) {
    let Ok(frame) = serde_json::from_slice::<Value>(&request.body) else {
        http::respond_json(stream, 200, &failure(Value::Null, "Not JSON"));
        return;
    };
    let method = frame["method"].as_str().unwrap_or_default();
    let request_id = frame.get("id").cloned().unwrap_or(Value::Null);
    let peer = request.capabilities();
    let local_ip = stream.local_addr().ok().map(|addr| addr.ip());
    let resolved_network = live.resolve_request_network(backend, local_ip, request);
    let caller = match rpc::caller(
        live,
        backend.store(),
        request.token(),
        peer,
        resolved_network
            .as_ref()
            .map(|(n, u)| (n.as_str(), u.as_str())),
    ) {
        Ok(caller) => caller,
        Err(e) => {
            http::respond_json(stream, 503, &failure(request_id, &e.to_string()));
            return;
        }
    };
    if caller.is_none() && method != CLAIM {
        http::respond_json(
            stream,
            401,
            &Rejected {
                error: ErrorMessage::new("Unauthorized"),
            },
        );
        return;
    }
    let params = params_of(&frame);
    let answer = if method == CLAIM {
        stream.peer_addr().map_err(Into::into).and_then(|addr| {
            rpc::claim(
                live,
                backend.store(),
                addr.ip(),
                peer,
                resolved_network,
                &params,
            )
        })
    } else {
        rpc::dispatch(live, backend, caller.as_ref(), peer, method, &params)
    };
    match answer {
        Ok(result) => {
            http::respond_json(
                stream,
                200,
                &Answer {
                    id: request_id,
                    result,
                },
            );
        }
        Err(e) => http::respond_json(stream, 200, &failure(request_id, &e.to_string())),
    }
}
/// The form on the pairing page, sent: pairs this browser and, when the web app is served, opens
/// it signed in.
fn pair_over_form(live: &Live, backend: &Core, stream: &mut TcpStream, request: &http::Request) {
    let form: HashMap<String, String> = url::form_urlencoded::parse(&request.body)
        .into_owned()
        .collect();
    let field = |name: &str| form.get(name).map(String::as_str).unwrap_or_default();
    let local_ip = stream.local_addr().ok().map(|addr| addr.ip());
    let resolved_network = live.resolve_request_network(backend, local_ip, request);
    let claimed = stream.peer_addr().map_err(Into::into).and_then(|addr| {
        pairing::claim(
            backend.store(),
            &live.shared.guesses,
            addr.ip(),
            field("code"),
            pairing::ClaimingDevice {
                name: field("name"),
                platform: "web",
                about: DeviceAbout::default(),
                capabilities: request.capabilities(),
                network: resolved_network,
            },
            now_ms(),
        )
    });
    match claimed {
        Ok((token, paired)) if live.web_dir.is_some() => {
            // The token is base64url, so it goes into the address as it is.
            let location = format!("/?token={token}");
            let mut headers = http::PAGE_HEADERS.to_vec();
            headers.push(("Location", &location));
            let body = http::paired_page(&paired.device.name, &token);
            http::respond(stream, 303, "See Other", &headers, body.as_bytes());
        }
        Ok((token, paired)) => {
            let body = http::paired_page(&paired.device.name, &token);
            http::respond(stream, 200, "OK", &http::PAGE_HEADERS, body.as_bytes());
        }
        Err(e) => {
            let body = http::pair_form(None, Some(&e.to_string()));
            http::respond(
                stream,
                400,
                "Bad Request",
                &http::PAGE_HEADERS,
                body.as_bytes(),
            );
        }
    }
}

/// A file of the web app, when one is served.
fn web_file(live: &Live, stream: &mut TcpStream, request: &http::Request) {
    let Some(root) = &live.web_dir else {
        http::respond(stream, 404, "Not Found", &[], b"");
        return;
    };
    match http::web_file(root, &request.path) {
        Ok(file) => match std::fs::read(&file) {
            Ok(body) => {
                let body = if request.method == "HEAD" {
                    Vec::new()
                } else {
                    body
                };
                http::respond(
                    stream,
                    200,
                    "OK",
                    &[("Content-Type", http::mime(&file))],
                    &body,
                );
            }
            Err(_) => http::respond(stream, 404, "Not Found", &[], b""),
        },
        Err(Refused::Outside) => {
            log::warn!("refused a request for a file outside the web folder");
            http::respond(stream, 403, "Forbidden", &[], b"");
        }
        Err(Refused::Missing) => http::respond(stream, 404, "Not Found", &[], b""),
    }
}
