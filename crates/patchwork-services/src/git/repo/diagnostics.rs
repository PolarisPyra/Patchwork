use std::process::Output;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::lifecycle::logging::{GIT_LOG, LogLevel, redact};

static NEXT_COMMAND: AtomicU64 = AtomicU64::new(1);
const CHUNK_CHARS: usize = 1200;

pub(crate) struct CommandLog {
    id: u64,
    started: Instant,
    failure_stdout: bool,
    metadata_stdout: bool,
    description: String,
}

impl CommandLog {
    pub(crate) fn start(root: &str, args: &[&str], attempt: u64) -> Self {
        let command = Self {
            id: NEXT_COMMAND.fetch_add(1, Ordering::Relaxed),
            started: Instant::now(),
            description: format!("cwd={root:?} attempt={attempt} git {args:?}"),
            metadata_stdout: matches!(
                super::run::subcommand(args),
                Some("rev-parse" | "symbolic-ref" | "status" | "worktree" | "merge-base")
            ),
            failure_stdout: matches!(
                super::run::subcommand(args),
                Some(
                    "merge"
                        | "rebase"
                        | "cherry-pick"
                        | "revert"
                        | "commit"
                        | "pull"
                        | "push"
                        | "fetch"
                        | "clone"
                        | "apply"
                        | "stash"
                        | "checkout"
                        | "switch"
                        | "worktree"
                )
            ),
        };
        command.text(LogLevel::Info, "start", &command.description);
        command
    }

    pub(crate) fn context(&self, text: &str) {
        self.text(LogLevel::Info, "context", text);
    }

    pub(crate) fn finish<E: std::fmt::Display>(&self, result: &Result<Output, E>) {
        let elapsed = self.started.elapsed().as_millis();
        match result {
            Ok(out) => {
                let level =
                    if !out.status.success() && (self.failure_stdout || !out.stderr.is_empty()) {
                        LogLevel::Error
                    } else {
                        LogLevel::Info
                    };
                if !out.status.success() {
                    self.text(level, "command", &self.description);
                }
                self.text(
                    level,
                    "finish",
                    &format!("{} elapsed_ms={elapsed}", out.status),
                );
                if !out.stderr.is_empty() {
                    self.text(level, "stderr", &String::from_utf8_lossy(&out.stderr));
                }
                let level = if !out.status.success() && self.failure_stdout {
                    LogLevel::Error
                } else if self.metadata_stdout {
                    LogLevel::Info
                } else {
                    LogLevel::Trace
                };
                if GIT_LOG.logs(level) && !out.stdout.is_empty() {
                    self.text(level, "stdout", &String::from_utf8_lossy(&out.stdout));
                }
            }
            Err(error) => {
                self.text(LogLevel::Error, "command", &self.description);
                self.text(
                    LogLevel::Error,
                    "failed",
                    &format!("{error} elapsed_ms={elapsed}"),
                );
            }
        }
    }

    fn text(&self, level: LogLevel, event: &str, text: &str) {
        if !GIT_LOG.logs(level) {
            return;
        }
        let text = redact(text);
        let mut chars = text.chars().peekable();
        let mut part = 1;
        while chars.peek().is_some() {
            let chunk: String = chars.by_ref().take(CHUNK_CHARS).collect();
            GIT_LOG.text(
                level,
                format!("[git {}] {event} part={part}: {chunk}", self.id),
            );
            part += 1;
        }
    }
}
