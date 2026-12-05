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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_only_the_newest_lines() {
        let mut log = ConnectionLog::default();
        for i in 0..KEPT_LINES + 5 {
            log.note(i as u64, format!("line {i}"));
        }
        let lines: Vec<_> = log.lines().collect();
        assert_eq!(lines.len(), KEPT_LINES);
        assert_eq!(lines[0], (5, "line 5"));
        assert_eq!(lines[KEPT_LINES - 1].1, format!("line {}", KEPT_LINES + 4));
    }

    #[test]
    fn the_summary_says_how_long_ago_each_line_was() {
        let mut session = Session::default();
        session.connection.pairing = Pairing::Connected("10.0.0.2:7311".into());
        session.connection.error = Some("Reconnecting".into());
        session.log.note(1_000, "connected to 10.0.0.2:7311");
        session.log.note(61_000, "the connection closed after 60s");
        let text = session.diagnostics(64_000);
        assert!(text.contains("Pairing: connected to 10.0.0.2:7311"));
        assert!(text.contains("Last error: Reconnecting"));
        assert!(text.contains("63s ago: connected to 10.0.0.2:7311"));
        assert!(text.contains("3s ago: the connection closed after 60s"));
    }

    #[test]
    fn starting_over_keeps_the_log() {
        let mut session = Session::default();
        session.log.note(1, "unpaired on the computer");
        session.start_over();
        assert_eq!(session.log.lines().count(), 1);
    }
}
