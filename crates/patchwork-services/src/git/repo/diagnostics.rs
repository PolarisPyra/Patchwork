use std::process::Output;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::lifecycle::logging::{GIT_LOG, LogLevel, redact};

static NEXT_COMMAND: AtomicU64 = AtomicU64::new(1);
const CHUNK_CHARS: usize = 1200;

pub(crate) struct CommandLog<'a> {
    id: u64,
    started: Instant,
    base_level: LogLevel,
    failure_stdout: bool,
    metadata_stdout: bool,
    root: &'a str,
    args: &'a [&'a str],
    attempt: u64,
}

fn subcommand_with_args<'a>(args: &'a [&'a str]) -> Option<(&'a str, &'a [&'a str])> {
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "-c" | "-C" => i += 2,
            a if a.starts_with('-') => i += 1,
            a => return Some((a, &args[i + 1..])),
        }
    }
    None
}

/// Whether `args` is a known read-only git probe whose routine start/finish/metadata logs belong
/// at `Debug` rather than default `Info`. Unknown or mutating commands stay at `Info`.
fn is_read_only(args: &[&str]) -> bool {
    let Some((cmd, rest)) = subcommand_with_args(args) else {
        return false;
    };
    match cmd {
        "rev-parse" | "status" | "diff" | "log" | "show" | "ls-files" | "rev-list" | "show-ref"
        | "merge-base" | "merge-tree" | "for-each-ref" | "blame" | "cat-file" | "ls-tree"
        | "check-ignore" | "diff-tree" | "diff-index" | "diff-files" => true,
        "symbolic-ref" => {
            !rest.iter().any(|a| matches!(*a, "-d" | "--delete"))
                && rest.iter().filter(|a| !a.starts_with('-')).count() <= 1
        }
        "worktree" => rest.first().copied() == Some("list"),
        "config" => {
            rest.iter()
                .any(|a| matches!(*a, "--get" | "--get-all" | "--list" | "-l" | "--get-regexp"))
                && !rest
                    .iter()
                    .any(|a| matches!(*a, "--unset" | "--unset-all" | "--add" | "--replace-all"))
        }
        "remote" => matches!(
            rest.iter().find(|a| !a.starts_with('-')).copied(),
            None | Some("show" | "get-url")
        ),
        _ => false,
    }
}

impl<'a> CommandLog<'a> {
    pub(crate) fn start(root: &'a str, args: &'a [&'a str], attempt: u64) -> Self {
        let base_level = if is_read_only(args) {
            LogLevel::Debug
        } else {
            LogLevel::Info
        };
        let command = Self {
            id: NEXT_COMMAND.fetch_add(1, Ordering::Relaxed),
            started: Instant::now(),
            base_level,
            root,
            args,
            attempt,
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
        if GIT_LOG.logs(command.base_level) {
            command.text(command.base_level, "start", &command.description());
        }
        command
    }

    pub(crate) fn context_with(&self, f: impl FnOnce() -> String) {
        if !GIT_LOG.logs(self.base_level) {
            return;
        }
        self.text(self.base_level, "context", &f());
    }

    pub(crate) fn finish<E: std::fmt::Display>(&self, result: &Result<Output, E>) {
        let elapsed = self.started.elapsed().as_millis();
        match result {
            Ok(out) => {
                let level =
                    if !out.status.success() && (self.failure_stdout || !out.stderr.is_empty()) {
                        LogLevel::Error
                    } else {
                        self.base_level
                    };
                if GIT_LOG.logs(level) {
                    if !out.status.success() {
                        self.text(level, "command", &self.description());
                    }
                    self.text(
                        level,
                        "finish",
                        &format!("{} elapsed_ms={elapsed}", out.status),
                    );
                    if !out.stderr.is_empty() {
                        self.text(level, "stderr", &String::from_utf8_lossy(&out.stderr));
                    }
                }
                let stdout_level = if !out.status.success() && self.failure_stdout {
                    LogLevel::Error
                } else if self.metadata_stdout {
                    self.base_level
                } else {
                    LogLevel::Trace
                };
                if GIT_LOG.logs(stdout_level) && !out.stdout.is_empty() {
                    self.text(
                        stdout_level,
                        "stdout",
                        &String::from_utf8_lossy(&out.stdout),
                    );
                }
            }
            Err(error) => {
                if GIT_LOG.logs(LogLevel::Error) {
                    self.text(LogLevel::Error, "command", &self.description());
                    self.text(
                        LogLevel::Error,
                        "failed",
                        &format!("{error} elapsed_ms={elapsed}"),
                    );
                }
            }
        }
    }

    fn description(&self) -> String {
        format!(
            "cwd={:?} attempt={} git {:?}",
            self.root, self.attempt, self.args
        )
    }

    fn text(&self, level: LogLevel, event: &str, text: &str) {
        if !GIT_LOG.logs(level) {
            return;
        }
        // Single-chunk lines pass straight to `GIT_LOG`, whose formatter already runs `redact()`
        // on the full message (<= 1200 chars, well below `MAX_TEXT_CHARS = 4000`). Multi-chunk
        // payloads must still redact before splitting so no secret can straddle a chunk boundary.
        if text.chars().nth(CHUNK_CHARS).is_none() {
            if !text.is_empty() {
                GIT_LOG.text(level, format!("[git {}] {event} part=1: {text}", self.id));
            }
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
