use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

pub use crate::harness::mcp_proxy::{OWN_SERVER, PROXY_ARG, run_proxy};

use crate::core::mcp::builtin;
use crate::core::mcp::client::{CALL_TIMEOUT, REQUEST_TIMEOUT, pool};
use crate::core::system::Locked;

static LISTENERS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn serve_session(
    stream: TcpStream,
    reader: BufReader<TcpStream>,
    server: &str,
    chat: Option<&str>,
) {
    let lines = reader.lines().map_while(Result::ok);
    let out = Arc::new(Mutex::new(stream));
    let reply = move |out: &Mutex<TcpStream>, v: Value| {
        let mut out = out.locked();
        let _ = writeln!(out, "{v}");
        let _ = out.flush();
    };
    let running: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
    let tokens: Arc<Mutex<HashMap<String, Value>>> = Arc::default();
    let listening = pool().get(server).cloned().filter(|_| chat.is_none());
    let listener = LISTENERS.fetch_add(1, Ordering::Relaxed);
    if let Some(entry) = &listening {
        let (tx, rx) = mpsc::channel::<Value>();
        entry.notices.locked().push((listener, tx));
        let (out, tokens) = (Arc::clone(&out), Arc::clone(&tokens));
        std::thread::spawn(move || {
            for mut notice in rx {
                if notice["method"] == "notifications/progress" {
                    let ours = notice["params"]["progressToken"].to_string();
                    let Some(theirs) = tokens.locked().get(&ours).cloned() else {
                        continue;
                    };
                    notice["params"]["progressToken"] = theirs;
                }
                let mut out = out.locked();
                if writeln!(out, "{notice}")
                    .and_then(|()| out.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
    }
    for line in lines {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = message["method"].as_str().unwrap_or_default().to_string();
        let Some(id) = message.get("id").cloned() else {
            if method == "notifications/cancelled" {
                let key = message["params"]["requestId"].to_string();
                if let Some(flag) = running.locked().get(&key) {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            continue;
        };
        let (out, running, server, tokens, chat) = (
            Arc::clone(&out),
            Arc::clone(&running),
            server.to_string(),
            Arc::clone(&tokens),
            chat.map(str::to_string),
        );
        let mut params = message["params"].clone();
        let token = params["_meta"]["progressToken"].clone();
        let ours = (!token.is_null()).then(|| {
            let ours = Value::from(format!("patchwork-{}", uuid::Uuid::new_v4().simple()));
            params["_meta"]["progressToken"] = ours.clone();
            tokens.locked().insert(ours.to_string(), token);
            ours
        });
        let stop = Arc::new(AtomicBool::new(false));
        running.locked().insert(id.to_string(), Arc::clone(&stop));
        std::thread::spawn(move || {
            let stopped = || stop.load(Ordering::Relaxed);
            let result = match &chat {
                Some(chat) => builtin::handle_request(chat, &method, &params, &stopped),
                None => pool()
                    .get(&server)
                    .cloned()
                    .ok_or_else(|| {
                        format!("Patchwork is not running the MCP server {server}").into()
                    })
                    .and_then(|entry| entry.connect())
                    .and_then(|conn| match method.as_str() {
                        "initialize" => Ok(conn.info.clone()),
                        "ping" => Ok(json!({})),
                        "tools/call" => {
                            let mut result =
                                conn.request(&method, params.clone(), CALL_TIMEOUT, &stopped)?;
                            super::apps::attach(&conn, &server, &params, &mut result);
                            Ok(result)
                        }
                        _ => conn.request(&method, params, REQUEST_TIMEOUT, &stopped),
                    }),
            };
            running.locked().remove(&id.to_string());
            if let Some(ours) = ours {
                tokens.locked().remove(&ours.to_string());
            }
            let answer = match result {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err(message) => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": message}})
                }
            };
            reply(&out, answer);
        });
    }
    if let Some(entry) = listening {
        entry.notices.locked().retain(|(id, _)| *id != listener);
    }
    running
        .locked()
        .values()
        .for_each(|stop| stop.store(true, Ordering::Relaxed));
}
