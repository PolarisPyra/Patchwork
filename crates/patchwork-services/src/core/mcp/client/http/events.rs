//! Server event streams, including the 2024 HTTP+SSE endpoint handshake.
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::HttpServer;
use crate::core::Error;
use crate::core::system::Locked;

const MAX_EVENT: u64 = 16 * 1024 * 1024;
const MAX_RECONNECT_FAILURES: u32 = 6;

pub(super) enum StreamError {
    Unsupported,
    Retryable(Error),
    Fatal(Error),
}

impl StreamError {
    pub(super) fn into_error(self) -> Error {
        match self {
            Self::Unsupported => "MCP event stream is not supported by this server".into(),
            Self::Retryable(e) | Self::Fatal(e) => e,
        }
    }
}

struct SseEvent {
    kind: String,
    data: String,
    id: Option<String>,
    retry: Option<Duration>,
}

fn event(reader: &mut impl BufRead) -> Result<SseEvent, Error> {
    let mut kind = String::new();
    let mut data = String::new();
    let mut id: Option<String> = None;
    let mut retry: Option<Duration> = None;
    let mut line = String::new();
    let mut frame = reader.take(MAX_EVENT);
    loop {
        line.clear();
        if frame
            .read_line(&mut line)
            .map_err(|_io| "Broken MCP event stream")?
            == 0
        {
            return Err("MCP event stream ended or exceeded the event size limit".into());
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            if !data.is_empty() || id.is_some() || retry.is_some() {
                if !data.is_empty() {
                    data.pop();
                }
                return Ok(SseEvent {
                    kind,
                    data,
                    id,
                    retry,
                });
            }
            kind.clear();
            frame.set_limit(MAX_EVENT);
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => value.clone_into(&mut kind),
            "data" => {
                data.push_str(value);
                data.push('\n');
            }
            "id" if !value.contains('\0') => {
                id = Some(value.to_string());
            }
            "retry" => {
                if let Ok(ms) = value.trim().parse::<u64>() {
                    retry = Some(Duration::from_millis(ms.clamp(100, 60_000)));
                }
            }
            _ => {}
        }
    }
}

impl HttpServer {
    fn record_sse_meta(&self, ev: &SseEvent) {
        if let Some(id) = &ev.id {
            if id.is_empty() {
                *self.last_event_id.locked() = None;
            } else {
                *self.last_event_id.locked() = Some(id.clone());
            }
        }
        if let Some(retry) = ev.retry {
            *self.retry_delay.locked() = Some(retry);
        }
    }

    pub(super) fn read_stream(
        &self,
        mut reader: impl BufRead,
        expected: Option<u64>,
    ) -> Result<Value, Error> {
        while self.alive.load(Ordering::Relaxed) {
            let ev = event(&mut reader)?;
            self.record_sse_meta(&ev);
            if ev.data.is_empty() || !matches!(ev.kind.as_str(), "" | "message") {
                continue;
            }
            let v: Value =
                serde_json::from_str(&ev.data).map_err(|_json| "Invalid MCP event JSON")?;
            if v["jsonrpc"] != "2.0" {
                return Err("Invalid MCP event version".into());
            }
            match (v.get("id"), v.get("method")) {
                (Some(id), Some(method)) if id.is_string() || id.is_i64() || id.is_u64() => {
                    let reply = if method == "ping" {
                        json!({"jsonrpc":"2.0","id":id,"result":{}})
                    } else {
                        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Not supported"}})
                    };
                    self.post(&reply)?;
                }
                (None, Some(method)) if method.is_string() => super::announce(&self.notices, &v),
                (Some(id), None) => {
                    if let Some(id) = id.as_u64() {
                        if expected == Some(id) {
                            return Ok(v);
                        }
                        if expected.is_none()
                            && let Some(tx) = self.waiters.locked().remove(&id)
                        {
                            let _ = tx.send(Ok(v));
                        }
                    }
                }
                _ => {}
            }
        }
        Err("MCP connection closed".into())
    }

    pub(in crate::core::mcp::client) fn listen(&self) {
        if self.legacy.locked().is_some() || self.session.locked().is_none() {
            return;
        }
        let server = self.clone();
        std::thread::spawn(move || {
            let mut failures = 0u32;
            while server.alive.load(Ordering::Relaxed) && server.session.locked().is_some() {
                let started = Instant::now();
                match server.open_stream(false) {
                    Ok(()) => {
                        if started.elapsed() >= Duration::from_secs(5) {
                            failures = 0;
                        } else {
                            failures = failures.saturating_add(1);
                        }
                    }
                    Err(StreamError::Unsupported | StreamError::Fatal(_)) => break,
                    Err(StreamError::Retryable(_)) => {
                        if started.elapsed() >= Duration::from_secs(5) {
                            failures = 1;
                        } else {
                            failures = failures.saturating_add(1);
                        }
                    }
                }
                if failures > MAX_RECONNECT_FAILURES || !server.alive.load(Ordering::Relaxed) {
                    break;
                }
                let backoff =
                    Duration::from_secs((1u64 << failures.saturating_sub(1).min(4)).min(30));
                let wait = server
                    .retry_delay
                    .locked()
                    .map_or(backoff, |server_retry| server_retry.max(backoff));
                let deadline = Instant::now() + wait;
                while server.alive.load(Ordering::Relaxed) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        });
    }

    fn call_stream_get(
        &self,
        legacy: bool,
        override_bearer: Option<&str>,
    ) -> Result<(ureq::http::Response<ureq::Body>, Option<String>), StreamError> {
        let mut req = self
            .http
            .get(&*self.url)
            .config()
            .timeout_global(None)
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_recv_body(None)
            .build()
            .header("Accept", "text/event-stream");
        if !legacy {
            let Some(session) = self.session.locked().clone() else {
                return Err(StreamError::Fatal("No MCP session".into()));
            };
            req = req
                .header("Mcp-Session-Id", session)
                .header("MCP-Protocol-Version", self.protocol.locked().clone());
            if let Some(last_id) = self.last_event_id.locked().clone() {
                req = req.header("Last-Event-ID", last_id);
            }
        }
        for (k, v) in self.headers.iter() {
            req = req.header(k, v);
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
                    .and_then(|name| super::super::oauth::bearer(name, &self.url))
            });
            if let Some(bearer) = bearer {
                req = req.header("Authorization", &bearer);
                used_bearer = Some(bearer);
            }
        }
        let resp = req
            .call()
            .map_err(|_io| StreamError::Retryable("Could not open the MCP event stream".into()))?;
        Ok((resp, used_bearer))
    }

    pub(super) fn open_stream(&self, legacy: bool) -> Result<(), StreamError> {
        let (mut resp, used_bearer) = self.call_stream_get(legacy, None)?;
        if resp.status().as_u16() == 401
            && let Some(name) = self.oauth.as_deref()
            && !self
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("authorization"))
            && let Some(fresh) =
                super::super::oauth::refresh_bearer(name, &self.url, used_bearer.as_deref())
        {
            let (retried, _) = self.call_stream_get(legacy, Some(&fresh))?;
            resp = retried;
        }
        let status = resp.status().as_u16();
        if !legacy && matches!(status, 404 | 405) {
            return Err(StreamError::Unsupported);
        }
        if !resp.status().is_success()
            || !resp
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .is_some_and(|v| {
                    v.split(';')
                        .next()
                        .is_some_and(|t| t.trim().eq_ignore_ascii_case("text/event-stream"))
                })
        {
            let err: Error = format!("MCP event stream answered {}", resp.status()).into();
            return Err(if matches!(status, 400..=499) {
                StreamError::Fatal(err)
            } else {
                StreamError::Retryable(err)
            });
        }
        let body = resp.into_body();
        if legacy {
            let mut reader = BufReader::new(body.into_reader());
            let ev = event(&mut reader).map_err(StreamError::Fatal)?;
            self.record_sse_meta(&ev);
            let (kind, path) = (ev.kind, ev.data);
            let base = url::Url::parse(&self.url)
                .map_err(|_url| StreamError::Fatal("Invalid MCP URL".into()))?;
            let endpoint = base
                .join(&path)
                .map_err(|_url| StreamError::Fatal("Invalid SSE endpoint".into()))?;
            if kind != "endpoint"
                || endpoint.origin() != base.origin()
                || !endpoint.username().is_empty()
                || endpoint.password().is_some()
                || endpoint.fragment().is_some()
            {
                return Err(StreamError::Fatal(
                    "Expected a same-origin MCP SSE endpoint".into(),
                ));
            }
            *self.legacy.locked() = Some(endpoint.into());
            let server = self.clone();
            std::thread::spawn(move || {
                let _ = server.read_stream(reader, None);
                server.alive.store(false, Ordering::Relaxed);
                server.waiters.locked().clear();
            });
        } else {
            self.read_stream(BufReader::new(body.into_reader()), None)
                .map_err(StreamError::Retryable)?;
        }
        Ok(())
    }

    pub(super) fn legacy_request(
        &self,
        id: u64,
        message: &Value,
        timeout: Duration,
    ) -> Result<Value, Error> {
        let (tx, rx) = mpsc::channel();
        self.waiters.locked().insert(id, tx);
        let result = (|| {
            if !self.alive.load(Ordering::Relaxed) {
                return Err("MCP stream closed".into());
            }
            let status = self.post_with_retry(message, timeout)?.status();
            if !status.is_success() {
                return Err(format!("MCP server answered {status}").into());
            }
            rx.recv_timeout(timeout)
                .map_err(|_closed| "MCP event stream closed or timed out")?
        })();
        self.waiters.locked().remove(&id);
        result
    }
}
