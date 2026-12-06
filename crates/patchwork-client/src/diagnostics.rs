//! What a person copies from Settings to report a problem: how the connection has gone, and
//! what the session holds.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use std::fmt::Write as _;

use crate::Session;
use crate::stores::Pairing;

/// How many lines the connection log keeps; older ones are dropped.
const KEPT_LINES: usize = 100;

/// What happened to the connection, newest last, each line with when it happened.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ConnectionLog {
    lines: VecDeque<(u64, String)>,
}

impl ConnectionLog {
    /// Adds `line`, which happened at `at` milliseconds since the Unix epoch.
    pub fn note(&mut self, at: u64, line: impl Into<String>) {
        if self.lines.len() == KEPT_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back((at, line.into()));
    }

    /// The lines kept, oldest first.
    pub fn lines(&self) -> impl Iterator<Item = (u64, &str)> {
        self.lines.iter().map(|(at, line)| (*at, line.as_str()))
    }
}

impl Session {
    /// A plain text summary of the session at `now`, in milliseconds since the Unix epoch:
    /// how pairing stands, the Patchwork's version, what the stores hold, the last error, and
    /// the connection log. It holds no token and no message text.
    #[must_use]
    pub fn diagnostics(&self, now: u64) -> String {
        let mut out = String::new();
        let pairing = match &self.connection.pairing {
            Pairing::Unpaired => "unpaired".to_string(),
            Pairing::Connecting => "connecting".to_string(),
            Pairing::Connected(address) => format!("connected to {address}"),
            Pairing::Failed(reason) => format!("failed: {reason}"),
        };
        let _ = writeln!(out, "Pairing: {pairing}");
        if let Some(server) = &self.server {
            let _ = writeln!(
                out,
                "Computer: Patchwork {} on {} (cap v{} min v{})",
                server.version,
                server.platform,
                server.capabilities.current.0,
                server.capabilities.min.0,
            );
        }
        let _ = writeln!(
            out,
            "Holds: {} projects, {} chats, {} messages open, {} approvals waiting",
            self.projects.list.len(),
            self.chats.list.len(),
            self.messages.list.len(),
            self.approvals.list.len(),
        );
        if let Some(error) = &self.connection.error {
            let _ = writeln!(out, "Last error: {error}");
        }
        let _ = writeln!(out, "Connection log:");
        for (at, line) in self.log.lines() {
            let ago = now.saturating_sub(at) / 1000;
            let _ = writeln!(out, "  {ago}s ago: {line}");
        }
        out
    }
}
