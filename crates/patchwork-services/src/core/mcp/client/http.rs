//! A server at a URL, spoken to over MCP's streamable HTTP.

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::{announce, Answer, CALL_TIMEOUT, Notices, PROTOCOL};

#[derive(Clone)]
pub(super) struct HttpServer {
    url: Arc<str>,
    headers: Arc<BTreeMap<String, String>>,
    oauth: Option<Arc<str>>,
    session: Arc<Mutex<Option<String>>>,
    protocol: Arc<Mutex<String>>,
    http: ureq::Agent,
    pub(super) alive: Arc<AtomicBool>,
    notices: Notices,
}

impl HttpServer {
    pub(super) fn new(
        url: &str,
        headers: &BTreeMap<String, String>,
        oauth: Option<&str>,
        notices: Notices,
    ) -> Self {
        let http = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_global(Some(CALL_TIMEOUT))
            .http_status_as_error(false)
            .build()
            .into();
        HttpServer {
            url: url.into(),
            headers: Arc::new(headers.clone()),
            oauth: oauth.map(Into::into),
            session: Arc::default(),
            protocol: Arc::new(Mutex::new(PROTOCOL.to_string())),
            http,
            alive: Arc::new(AtomicBool::new(true)),
            notices,
        }
    }

    pub(super) fn set_protocol(&self, version: &str) {
        *self.protocol.locked() = version.to_string();
    }

    pub(super) fn post(&self, message: &Value) -> Result<ureq::http::Response<ureq::Body>, Error> {
        self.post_with_bearer(message, None).map(|(r, _)| r)
    }

    fn post_with_bearer(
        &self,
        message: &Value,
        override_bearer: Option<&str>,
    ) -> Result<(ureq::http::Response<ureq::Body>, Option<String>), Error> {
        let protocol = self.protocol.locked().clone();
        let mut request = self
            .http
            .post(&*self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", protocol);
        if let Some(session) = self.session.locked().as_deref() {
            request = request.header("Mcp-Session-Id", session);
        }
        for (name, value) in self.headers.iter() {
            request = request.header(name, value);
        }
        let mut used_bearer = None;
        if !self
            .headers
            .keys()
            .any(|k| k.eq_ignore_ascii_case("authorization"))
        {
            let bearer = override_bearer.map(String::from).or_else(|| {
                self.oauth
                    .as_deref()
                    .and_then(|name| super::oauth::bearer(name, &self.url))
            });
            if let Some(bearer) = bearer {
                request = request.header("Authorization", &bearer);
                used_bearer = Some(bearer);
            }
        }
        let response = request.send(message.to_string()).map_err(|e| {
            self.alive.store(false, Ordering::Relaxed);
            crate::core::system::unreachable(&self.url, &e)
        })?;
        if let Some(session) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session.locked() = Some(session.into());
        }
        Ok((response, used_bearer))
    }

    pub(super) fn send_request(&self, id: u64, message: Value) -> Answer {
        let (tx, rx) = mpsc::channel();
        let server = self.clone();
        std::thread::spawn(move || {
            let _ = tx.send(server.request(id, &message));
        });
        rx
    }

    fn request(&self, id: u64, message: &Value) -> Result<Value, Error> {
        let (mut response, used_bearer) = self.post_with_bearer(message, None)?;
        if response.status().as_u16() == 401
            && let Some(name) = self.oauth.as_deref()
            && !self
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("authorization"))
            && let Some(fresh) =
                super::oauth::refresh_bearer(name, &self.url, used_bearer.as_deref())
        {
            let (retried, _) = self.post_with_bearer(message, Some(&fresh))?;
            response = retried;
        }
        let status = response.status().as_u16();
        if status == 404 && self.session.locked().is_some() {
            self.alive.store(false, Ordering::Relaxed);
            return Err("The MCP server ended its session".into());
        }
        if !response.status().is_success() {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            let hint = if matches!(status, 401 | 403) {
                " Sign in, or check the server's headers."
            } else {
                ""
            };
            return Err(format!(
                "The MCP server answered {status}: {}.{hint}",
                text.trim().chars().take(300).collect::<String>()
            )
            .into());
        }
        let sse = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.to_ascii_lowercase().starts_with("text/event-stream"));
        let mut body = response.into_body().into_reader();
        if !sse {
            let mut text = String::new();
            body.read_to_string(&mut text).map_err(|e| e.to_string())?;
            return serde_json::from_str(&text)
                .map_err(|e| format!("The MCP server sent bad JSON: {e}").into());
        }
        let handle_event = |raw: String| -> Option<Value> {
            let v = serde_json::from_str::<Value>(&raw).ok()?;
            match (v.get("id").filter(|id| !id.is_null()), v.get("method")) {
                (Some(req_id), Some(method)) => {
                    let reply = if method == "ping" {
                        json!({"jsonrpc": "2.0", "id": req_id, "result": {}})
                    } else {
                        json!({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": "Not supported"}})
                    };
                    let _ = self.post(&reply);
                    None
                }
                (Some(resp_id), None) if resp_id.as_u64() == Some(id) => Some(v),
                (None, Some(_)) => {
                    announce(&self.notices, &v);
                    None
                }
                _ => None,
            }
        };
        let mut data = String::new();
        for line in BufReader::new(body).lines() {
            let line = line.map_err(|e| format!("The MCP server's reply broke off: {e}"))?;
            if let Some(chunk) = line.strip_prefix("data:") {
                let chunk = chunk.strip_prefix(' ').unwrap_or(chunk);
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(chunk);
            } else if line.is_empty()
                && !data.is_empty()
                && let Some(answer) = handle_event(std::mem::take(&mut data))
            {
                return Ok(answer);
            }
        }
        if !data.is_empty()
            && let Some(answer) = handle_event(data)
        {
            return Ok(answer);
        }
        Err("The MCP server ended its reply without an answer".into())
    }
}

// ---- Sharing servers with the CLIs ----------------------------------------------------------
//
// Claude Code and Codex would start their own copy of a server Patchwork already runs. Most
// servers run fine twice, and each copy keeps its client's session apart, but some fight over a
// port, a lock, or a program they drive. For a server the user sets to be shared, CLI turns
// instead start Patchwork's binary as a relay (`--mcp-proxy`), which passes the CLI's messages
// to the copy Patchwork runs. The relay reaches Patchwork over a local socket; the port and a token that
// proves the caller may use it are in a file only the user can read.

/// Whether a server's error says it wants a sign-in: it answered 401 or 403.
pub(super) fn needs_sign_in(error: &str) -> bool {
    error.contains("answered 401") || error.contains("answered 403")
}
