//! A server run as a command, speaking JSON-RPC over its stdin and stdout.

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufReader, Read, Write};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};

use super::{announce, Answer, Notices, Waiters};

const MAX_STDERR_TAIL: usize = 4096;

pub(super) struct StdioServer {
    child: Mutex<Option<Child>>,
    /// Feeds the thread that writes to the server's stdin, so a server that has stopped reading
    /// holds up neither a caller nor the thread reading its answers.
    stdin: mpsc::SyncSender<String>,
    pub(super) waiters: Waiters,
    /// Set once the server's output has ended, after which no request is answered.
    closed: Arc<AtomicBool>,
    /// Bounded tail of the server's stderr for diagnostics if it fails or exits.
    stderr: Arc<Mutex<VecDeque<u8>>>,
}

impl StdioServer {
    pub(super) fn spawn(
        command: &str,
        args: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&str>,
        notices: Notices,
    ) -> Result<Self, Error> {
        let mut cmd = crate::core::provider::user_command(command.trim());
        cmd.args(args)
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cwd) = cwd.map(str::trim).filter(|c| !c.is_empty()) {
            cmd.current_dir(cwd);
        }
        // Its own process group, so stopping it also stops what it started (npx's node).
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
        let mut child = crate::core::provider::command_size::spawn(
            &mut cmd,
            &format!("the MCP server {command}"),
        )
        .map_err(|e| format!("Could not start {command}: {e}"))?;
        let mut pipe = child.stdin.take().ok_or("No stdin")?;
        let (stdin, lines) = mpsc::sync_channel::<String>(64);
        std::thread::spawn(move || {
            for line in lines {
                if writeln!(pipe, "{line}")
                    .and_then(|()| pipe.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let stderr = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(mut err_pipe) = child.stderr.take() {
            let buf_tail = Arc::clone(&stderr);
            std::thread::spawn(move || {
                let mut chunk = [0u8; 1024];
                loop {
                    match err_pipe.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let mut tail = buf_tail.locked();
                            for &byte in &chunk[..n] {
                                if tail.len() >= MAX_STDERR_TAIL {
                                    tail.pop_front();
                                }
                                tail.push_back(byte);
                            }
                        }
                    }
                }
            });
        }
        let stdout = child.stdout.take().ok_or("No stdout")?;

        let waiters: Waiters = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));
        {
            let (waiters, stdin) = (Arc::clone(&waiters), stdin.clone());
            let closed = Arc::clone(&closed);
            std::thread::spawn(move || {
                for line in crate::core::system::lossy_lines(BufReader::new(stdout)) {
                    let Ok(v) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if v["jsonrpc"] != "2.0" {
                        continue;
                    }
                    match (v.get("id").filter(|id| !id.is_null()), v.get("method")) {
                        (Some(id), Some(method)) => {
                            let reply = if method == "ping" {
                                json!({"jsonrpc": "2.0", "id": id, "result": {}})
                            } else {
                                json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Not supported"}})
                            };
                            let _ = stdin.try_send(reply.to_string());
                        }
                        (Some(id), None) => {
                            let waiter = id.as_u64().and_then(|id| waiters.locked().remove(&id));
                            if let Some(waiter) = waiter {
                                let _ = waiter.send(Ok(v));
                            }
                        }
                        (None, Some(_)) => announce(&notices, &v),
                        _ => {}
                    }
                }
                // The server exited: wake everyone still waiting, and turn down who asks next.
                closed.store(true, Ordering::SeqCst);
                waiters.locked().clear();
            })
        };
        Ok(StdioServer {
            child: Mutex::new(Some(child)),
            stdin,
            waiters,
            closed,
            stderr,
        })
    }

    pub(super) fn stderr_tail(&self) -> Option<String> {
        let bytes: Vec<u8> = self.stderr.locked().iter().copied().collect();
        if bytes.is_empty() {
            return None;
        }
        let raw = String::from_utf8_lossy(&bytes);
        let cleaned = raw
            .lines()
            .rev()
            .map(|line| {
                line.chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect::<String>()
            })
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .find(|line| !line.is_empty())?;
        let truncated: String = cleaned.chars().take(240).collect();
        Some(truncated)
    }

    pub(super) fn alive(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
            && self
                .child
                .locked()
                .as_mut()
                .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    /// Actively terminates the stdio child process group and wakes all pending waiters, even
    /// while another caller still holds an `Arc` to the server.
    pub(super) fn stop(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.waiters.locked().clear();
        if let Some(mut child) = self.child.locked().take() {
            crate::providers::core::stop(&mut child);
        }
    }

    pub(super) fn send(&self, message: &Value) -> Result<(), Error> {
        match self.stdin.try_send(message.to_string()) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err("The MCP server input queue is full".into()),
            Err(mpsc::TrySendError::Disconnected(_)) => Err("The MCP server closed".into()),
        }
    }

    pub(super) fn send_request(&self, id: u64, message: &Value) -> Result<Answer, Error> {
        let (tx, rx) = mpsc::channel();
        self.waiters.locked().insert(id, tx);
        // Checked after the waiter is in, so one the reader's last sweep missed is not left
        // waiting for an answer that cannot come.
        let sent = if self.closed.load(Ordering::SeqCst) {
            Err("The MCP server closed".into())
        } else {
            self.send(message)
        };
        if let Err(e) = sent {
            self.waiters.locked().remove(&id);
            return Err(e);
        }
        Ok(rx)
    }
}

impl Drop for StdioServer {
    fn drop(&mut self) {
        if let Some(mut child) = self
            .child
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            crate::providers::core::stop(&mut child);
        }
    }
}
