//! Short-lived `grok agent stdio` clients for status probes, account details and usage reads.
//!
//! Only the official ACP JSON-RPC interface is spoken, and credentials never leave the CLI.

use std::io::{BufReader, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::platform::files::paths::home_dir;
use crate::platform::processes::running::{SIGKILL, signal_process_group};
use crate::providers::core::command_size;

use super::cli::grok_command_in;
use super::probe::client_info;

/// How long any one read-only request to a short-lived Grok process may take.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Extracts a human-readable error message from a JSON-RPC `error` object, including any
/// explanation Grok puts under `data.message` (or a string `data`).
#[must_use]
pub fn error_message(error: &Value) -> Option<String> {
    let top = error["message"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let detail = error
        .get("data")
        .and_then(|data| data["message"].as_str().or_else(|| data.as_str()))
        .map(str::trim)
        .filter(|text| !text.is_empty());
    match (top, detail) {
        (Some(top), Some(detail)) => {
            let top_lower = top.to_lowercase();
            let detail_lower = detail.to_lowercase();
            if detail_lower.contains(&top_lower) {
                Some(detail.to_string())
            } else if top_lower.contains(&detail_lower) {
                Some(top.to_string())
            } else {
                Some(format!("{top}: {detail}"))
            }
        }
        (Some(top), None) => Some(top.to_string()),
        (None, Some(detail)) => Some(detail.to_string()),
        (None, None) => None,
    }
}

/// A running `grok agent --no-leader stdio` process that Patchwork sends a few requests to and
/// then stops.
pub(crate) struct AcpClient {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    reader: Option<std::thread::JoinHandle<()>>,
    next_id: u64,
}

impl Drop for AcpClient {
    fn drop(&mut self) {
        self.close();
    }
}

impl AcpClient {
    /// Starts a Grok ACP server in its own process, reading the profile in `profile` as
    /// `GROK_HOME` or the user's own `~/.grok` when None.
    pub(crate) fn start(profile: Option<&Path>) -> Result<Self, String> {
        let mut cmd = grok_command_in(profile).map_err(|e| e.to_string())?;
        cmd.args(["agent", "--no-leader", "stdio"])
            .current_dir(home_dir().unwrap_or_else(|| std::path::PathBuf::from(".")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child =
            command_size::spawn(&mut cmd, "grok agent stdio").map_err(|e| e.to_string())?;
        let pid = child.id();
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            signal_process_group(pid, SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
            return Err("Grok ACP stdio is unavailable".into());
        };
        let (tx, lines) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            for line in crate::platform::lossy_lines(BufReader::new(stdout)) {
                let Ok(value) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if tx.send(value).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child: Some(child),
            stdin: Some(stdin),
            lines,
            reader: Some(reader),
            next_id: 1,
        })
    }

    /// Sends the ACP `initialize` request and returns its result.
    pub(crate) fn initialize(&mut self) -> Result<Value, String> {
        let params = json!({
            "protocolVersion": 1,
            "clientInfo": client_info(),
            "clientCapabilities": {
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
            },
        });
        self.request("initialize", &params, REQUEST_TIMEOUT)
    }

    /// Sends a JSON-RPC request with `method` and `params`, waiting up to `timeout` for its
    /// answer. Returns the result, or the error message the agent sent.
    pub(crate) fn request(
        &mut self,
        method: &str,
        params: &Value,
        timeout: Duration,
    ) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let Some(stdin) = self.stdin.as_mut() else {
            return Err("Grok ACP stdio is closed".into());
        };
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        if writeln!(stdin, "{line}")
            .and_then(|()| stdin.flush())
            .is_err()
        {
            return Err("Could not write to the Grok ACP server".into());
        }
        let deadline = Instant::now() + timeout;
        loop {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return Err(format!("Grok did not answer `{method}` in time"));
            };
            let Ok(value) = self.lines.recv_timeout(left) else {
                return Err(format!("Grok did not answer `{method}` in time"));
            };
            // A server-initiated request or notification is not our answer.
            if value.get("method").is_some() || value["id"] != id {
                continue;
            }
            if let Some(error) = value.get("error").filter(|e| !e.is_null()) {
                let message =
                    error_message(error).unwrap_or_else(|| "Grok refused the request".to_string());
                return Err(message);
            }
            return Ok(value["result"].clone());
        }
    }

    /// Calls an official `x.ai/*` ACP extension method, which the CLI names `_x.ai/*` on the
    /// wire.
    pub(crate) fn ext(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.request(&format!("_x.ai/{method}"), params, REQUEST_TIMEOUT)
    }

    fn close(&mut self) {
        self.stdin.take();
        if let Some(mut child) = self.child.take() {
            signal_process_group(child.id(), SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
