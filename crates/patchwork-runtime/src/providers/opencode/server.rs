//! The OpenCode server a turn starts and stops, and the HTTP calls made to it.

use std::io::{BufReader, Read};
use std::process::{Child, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use base64::Engine;
use crate::providers::core::command_size;
use crate::platform::Error;
use serde_json::Value;

use crate::providers::opencode::bridge::{Request, START_TIMEOUT, log_error};

/// The private server, stopped when the turn ends.
pub struct Server {
    child: Child,
    pub url: String,
    pub password: String,
}

impl Server {
    pub fn start(request: &Request) -> Result<Self, Error> {
        Self::start_with(&request.bin, Some(&request.root), START_TIMEOUT)
    }

    pub fn start_with(bin: &str, root: Option<&str>, timeout: Duration) -> Result<Self, Error> {
        let password = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let mut cmd = crate::platform::host_command(bin);
        cmd.args(["serve", "--hostname", "127.0.0.1", "--port", "0"])
            .env("OPENCODE_PASSWORD", &password)
            .env_remove("OPENCODE_SERVER_PASSWORD")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(root) = root {
            cmd.current_dir(root).env("PWD", root);
        }
        let mut child = command_size::spawn(&mut cmd, "opencode serve")
            .map_err(|e| format!("Failed to start OpenCode: {e}"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or("OpenCode's output is unavailable")?;
        let stderr = child
            .stderr
            .take()
            .ok_or("OpenCode's output is unavailable")?;
        std::thread::spawn(move || {
            for line in crate::platform::lossy_lines(BufReader::new(stderr)) {
                log_error(&line);
            }
        });
        let (found, url) = mpsc::channel();
        std::thread::spawn(move || {
            let mut found = Some(found);
            for line in crate::platform::lossy_lines(BufReader::new(stdout)) {
                if let Some(url) = line.split("server listening on").nth(1)
                    && let Some(found) = found.take()
                {
                    let _ = found.send(url.trim().to_string());
                }
            }
        });
        let mut server = Server {
            child,
            url: String::new(),
            password,
        };
        server.url = url
            .recv_timeout(timeout)
            .map_err(|_discarded| "OpenCode's server did not start".to_string())?;
        Ok(server)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Requests to the server, with its Basic credentials.
#[derive(Clone)]
pub struct Api {
    agent: ureq::Agent,
    stream_agent: ureq::Agent,
    base: String,
    auth: String,
}

impl Api {
    pub fn new(base: &str, password: &str) -> Self {
        let config = |timeout| {
            ureq::Agent::config_builder()
                .timeout_global(timeout)
                .http_status_as_error(false)
                .build()
                .into()
        };
        let credentials =
            base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}"));
        Api {
            agent: config(Some(Duration::from_secs(30))),
            stream_agent: config(None),
            base: base.trim_end_matches('/').to_string(),
            auth: format!("Basic {credentials}"),
        }
    }

    pub fn get(&self, path: &str) -> Result<Value, Error> {
        let response = self
            .agent
            .get(format!("{}{path}", self.base))
            .header("Authorization", &self.auth)
            .call();
        read(path, response)
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value, Error> {
        let response = self
            .agent
            .post(format!("{}{path}", self.base))
            .header("Authorization", &self.auth)
            .send_json(body);
        read(path, response)
    }

    pub fn put(&self, path: &str, body: &Value) -> Result<Value, Error> {
        let response = self
            .agent
            .put(format!("{}{path}", self.base))
            .header("Authorization", &self.auth)
            .send_json(body);
        read(path, response)
    }

    pub fn patch(&self, path: &str, body: &Value) -> Result<Value, Error> {
        let response = self
            .agent
            .patch(format!("{}{path}", self.base))
            .header("Authorization", &self.auth)
            .send_json(body);
        read(path, response)
    }

    pub fn delete(&self, path: &str) -> Result<Value, Error> {
        let response = self
            .agent
            .delete(format!("{}{path}", self.base))
            .header("Authorization", &self.auth)
            .call();
        read(path, response)
    }

    pub fn stream(&self, path: &str) -> Result<impl Read + Send + 'static, Error> {
        let response = self
            .stream_agent
            .get(format!("{}{path}", self.base))
            .header("Authorization", &self.auth)
            .call()
            .map_err(|e| format!("OpenCode's event stream failed: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("OpenCode's event stream answered {}", response.status()).into());
        }
        Ok(response.into_body().into_reader())
    }
}

pub fn read(
    path: &str,
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<Value, Error> {
    let mut response = response.map_err(|e| format!("OpenCode request {path} failed: {e}"))?;
    let status = response.status();
    let text = response.body_mut().read_to_string().unwrap_or_default();
    let body = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(body);
    }
    let message = body["message"].as_str().map_or(text, String::from);
    Err(format!("OpenCode refused {path} ({status}): {message}").into())
}
