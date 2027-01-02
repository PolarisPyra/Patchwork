//! A server at a URL, spoken to over MCP's streamable HTTP.

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::BTreeMap;
use std::io::{BufReader, Read};
mod events;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use super::{announce, Answer, CALL_TIMEOUT, Notices, PROTOCOL};

pub(super) fn tls_config() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build()
}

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
    legacy: Arc<Mutex<Option<String>>>,
    last_event_id: Arc<Mutex<Option<String>>>,
    retry_delay: Arc<Mutex<Option<Duration>>>,
    waiters: super::Waiters,
    active: Arc<std::sync::atomic::AtomicUsize>,
}

impl HttpServer {
    pub(super) fn new(
        url: &str,
        headers: &BTreeMap<String, String>,
        oauth: Option<&str>,
        notices: Notices,
    ) -> Self {
        let http = ureq::Agent::config_builder()
            .max_redirects(0)
            .tls_config(super::http::tls_config())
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
            legacy: Arc::default(),
            last_event_id: Arc::default(),
            retry_delay: Arc::default(),
            waiters: Arc::default(),
            active: Arc::default(),
        }
    }

    pub(super) fn close(&self) {
        self.alive.store(false, Ordering::Relaxed);
        self.waiters.locked().clear();
        let Some(session) = self.session.locked().take() else {
            return;
        };
        let server = self.clone();
        std::thread::spawn(move || {
            let mut request = server
                .http
                .delete(&*server.url)
                .config()
                .timeout_global(Some(Duration::from_secs(5)))
                .build()
                .header("Mcp-Session-Id", session)
                .header("MCP-Protocol-Version", server.protocol.locked().clone());
            for (key, value) in server.headers.iter() {
                request = request.header(key, value);
            }
            if !server
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("authorization"))
                && let Some(name) = server.oauth.as_deref()
                && let Some(bearer) = super::oauth::bearer(name, &server.url)
            {
                request = request.header("Authorization", bearer);
            }
            let _ = request.call();
        });
    }

    pub(super) fn set_protocol(&self, version: &str) {
        *self.protocol.locked() = version.to_string();
    }

    pub(super) fn post(&self, message: &Value) -> Result<ureq::http::Response<ureq::Body>, Error> {
        self.post_with_retry(message, super::REQUEST_TIMEOUT)
    }

    pub(super) fn post_with_retry(
        &self,
        message: &Value,
        timeout: Duration,
    ) -> Result<ureq::http::Response<ureq::Body>, Error> {
        let (response, used_bearer) = self.post_with_bearer(message, None, timeout)?;
        if response.status().as_u16() == 401
            && let Some(name) = self.oauth.as_deref()
            && !self
                .headers
                .keys()
                .any(|k| k.eq_ignore_ascii_case("authorization"))
            && let Some(fresh) =
                super::oauth::refresh_bearer(name, &self.url, used_bearer.as_deref())
        {
            return self
                .post_with_bearer(message, Some(&fresh), timeout)
                .map(|(r, _)| r);
        }
        Ok(response)
    }

    fn post_with_bearer(
        &self,
        message: &Value,
        override_bearer: Option<&str>,
        timeout: Duration,
    ) -> Result<(ureq::http::Response<ureq::Body>, Option<String>), Error> {
        let protocol = self.protocol.locked().clone();
        let mut request = self
            .http
            .post(self.legacy.locked().as_deref().unwrap_or(&self.url))
            .config()
            .timeout_global(Some(timeout))
            .build()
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
            crate::core::system::unreachable("the MCP server", &e)
        })?;
        if message["method"] == "initialize"
            && response.status().is_success()
            && let Some(session) = response
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
        {
            if session.is_empty() || !session.bytes().all(|c| c.is_ascii_graphic()) {
                return Err("Invalid MCP session ID".into());
            }
            *self.session.locked() = Some(session.into());
            if !self.alive.load(Ordering::Relaxed) {
                self.close();
            }
        }
        Ok((response, used_bearer))
    }

    pub(super) fn send_request(&self, id: u64, message: Value, timeout: Duration) -> Answer {
        let (tx, rx) = mpsc::channel();
        if self.active.fetch_add(1, Ordering::Relaxed) >= 32 {
            self.active.fetch_sub(1, Ordering::Relaxed);
            let _ = tx.send(Err("MCP HTTP concurrency limit reached".into()));
            return rx;
        }
        let server = self.clone();
        std::thread::spawn(move || {
            let result = server.request(id, &message, timeout);
            server.active.fetch_sub(1, Ordering::Relaxed);
            let _ = tx.send(result);
        });
        rx
    }

    fn request(&self, id: u64, message: &Value, timeout: Duration) -> Result<Value, Error> {
        const LIMIT: u64 = 16 * 1024 * 1024;
        if self.legacy.locked().is_some() {
            return self.legacy_request(id, message, timeout);
        }
        let response = self.post_with_retry(message, timeout)?;
        let status = response.status().as_u16();
        if matches!(status, 404 | 405) && message["method"] == "initialize" {
            drop(response);
            self.open_stream(true)
                .map_err(events::StreamError::into_error)?;
            return self.legacy_request(id, message, timeout);
        }
        if status == 404 && self.session.locked().is_some() {
            self.alive.store(false, Ordering::Relaxed);
            return Err("The MCP server ended its session".into());
        }
        if !response.status().is_success() {
            let hint = if matches!(status, 401 | 403) {
                " Sign in, or check the server's headers."
            } else {
                ""
            };
            return Err(format!("The MCP server answered {status}.{hint}").into());
        }
        let sse = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.to_ascii_lowercase().starts_with("text/event-stream"));
        if sse {
            return self.read_stream(BufReader::new(response.into_body().into_reader()), Some(id));
        }
        let mut body = response.into_body().into_reader().take(LIMIT + 1);
        let mut text = String::new();
        body.read_to_string(&mut text).map_err(|e| e.to_string())?;
        if body.limit() == 0 {
            return Err("MCP response exceeds 16 MiB".into());
        }
        serde_json::from_str(&text).map_err(|_json| "Invalid MCP response JSON".into())
    }
    pub(super) fn cancel(&self, id: u64) {
        self.waiters.locked().remove(&id);
    }
}

/// Whether a server's error says it wants a sign-in: it answered 401 or 403.
pub(super) fn needs_sign_in(error: &str) -> bool {
    error.contains("answered 401") || error.contains("answered 403")
}
