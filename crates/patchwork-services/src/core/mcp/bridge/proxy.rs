use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use serde_json::{Value, json};

pub use crate::harness::mcp_proxy::{OWN_SERVER, PROXY_ARG, run_proxy};

use crate::core::mcp::builtin;
use crate::core::mcp::client::{
    Conn, REQUEST_TIMEOUT, RpcError, ensure_entry, next_listener_id, notices_for,
    release_subscriptions,
};
use crate::core::system::Locked;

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
    let subscribed: Arc<Mutex<HashSet<String>>> = Arc::default();
    let notices = chat.is_none().then(|| notices_for(server));
    let listener = next_listener_id();
    if let Some(notices) = &notices {
        let (tx, rx) = mpsc::channel::<Value>();
        notices.locked().push((listener, tx));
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
    let mut handles: Vec<JoinHandle<()>> = Vec::new();
    for line in lines {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["jsonrpc"] != "2.0" || !message["method"].is_string() {
            continue;
        }
        let method = message["method"].as_str().unwrap_or_default().to_string();
        let Some(id) = message.get("id").filter(|id| !id.is_null()).cloned() else {
            if method == "notifications/cancelled" {
                let key = message["params"]["requestId"].to_string();
                if let Some(flag) = running.locked().get(&key) {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            continue;
        };
        if !id.is_string() && !id.is_i64() && !id.is_u64() {
            continue;
        }
        if running.locked().contains_key(&id.to_string()) {
            continue;
        }
        if running.locked().len() >= 32 {
            reply(
                &out,
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":"Too many concurrent MCP requests"}}),
            );
            continue;
        }
        let (out, running, server, tokens, chat, subscribed) = (
            Arc::clone(&out),
            Arc::clone(&running),
            server.to_string(),
            Arc::clone(&tokens),
            chat.map(str::to_string),
            Arc::clone(&subscribed),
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
        handles.retain(|h| !h.is_finished());
        handles.push(std::thread::spawn(move || {
            let stopped = || stop.load(Ordering::Relaxed);
            let result = match &chat {
                Some(chat) => builtin::handle_request(chat, &method, &params, &stopped),
                None => relay_request(&server, &method, &params, &subscribed, &stopped),
            };
            running.locked().remove(&id.to_string());
            if let Some(ours) = ours {
                tokens.locked().remove(&ours.to_string());
            }
            let answer = match result {
                Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                Err(RpcError { code, message }) => {
                    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
                }
            };
            reply(&out, answer);
        }));
    }

    if let Some(notices) = notices {
        notices.locked().retain(|(id, _)| *id != listener);
    }
    running
        .locked()
        .values()
        .for_each(|stop| stop.store(true, Ordering::Relaxed));
    for handle in handles {
        let _ = handle.join();
    }
    if chat.is_none() {
        let uris = std::mem::take(&mut *subscribed.locked());
        release_subscriptions(server, &uris);
    }
}

fn relay_request(
    server: &str,
    method: &str,
    params: &Value,
    subscribed: &Arc<Mutex<HashSet<String>>>,
    stopped: &dyn Fn() -> bool,
) -> Result<Value, RpcError> {
    let entry = ensure_entry(server).ok_or_else(|| {
        RpcError::internal(format!("Patchwork is not running the MCP server {server}"))
    })?;
    if method == "resources/unsubscribe"
        && let Some(uri) = params["uri"].as_str().filter(|u| !u.is_empty())
    {
        let owned = subscribed.locked().remove(uri);
        if owned && !entry.remove_subscription(uri) {
            return Ok(json!({}));
        }
    }
    let conn = entry.connect().map_err(RpcError::internal)?;
    let call_timeout = entry.config.call_timeout();
    let run_on = |conn: &Arc<Conn>| match method {
        "initialize" => Ok(conn.info.clone()),
        "ping" => Ok(json!({})),
        "tools/call" => {
            let mut result = conn.request_raw(method, params.clone(), call_timeout, stopped)?;
            super::apps::attach(conn, server, params, &mut result, stopped);
            Ok(result)
        }
        _ => conn.request_raw(method, params.clone(), REQUEST_TIMEOUT, stopped),
    };
    let safe_to_retry = matches!(
        method,
        "initialize"
            | "ping"
            | "tools/list"
            | "resources/list"
            | "resources/templates/list"
            | "prompts/list"
    );
    let result = match run_on(&conn) {
        Err(_) if safe_to_retry && !conn.alive() && !stopped() => {
            let fresh = entry.connect().map_err(RpcError::internal)?;
            run_on(&fresh)
        }
        other => other,
    };
    if result.is_ok()
        && method == "resources/subscribe"
        && let Some(uri) = params["uri"].as_str().filter(|u| !u.is_empty())
        && subscribed.locked().insert(uri.to_string())
    {
        entry.add_subscription(uri);
    }
    result
}
