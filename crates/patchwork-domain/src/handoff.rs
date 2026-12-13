use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::chats::{Chat, CheckStatus, Role};

fn clip(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

#[must_use]
pub fn build_handoff_brief(chat: &Chat, project_name: Option<&str>) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Task handoff: {}", chat.title);
    if let Some(project) = project_name {
        let _ = writeln!(out, "Project: {project}");
    }
    let _ = writeln!(out);

    if let Some(first_user) = chat.messages.iter().find(|m| m.role == Role::User)
        && !first_user.text.trim().is_empty()
    {
        let _ = writeln!(out, "## Objective");
        let _ = writeln!(out, "{}\n", clip(&first_user.text, 600));
    }

    let files: BTreeSet<&str> = chat
        .messages
        .iter()
        .flat_map(|m| m.files.iter().map(String::as_str))
        .collect();
    if !files.is_empty() {
        let _ = writeln!(out, "## Files modified");
        for path in &files {
            let _ = writeln!(out, "- `{path}`");
        }
        let _ = writeln!(out);
    }

    if let Some(last_reply) = chat
        .messages
        .iter()
        .rev()
        .find(|m| m.role == Role::Assistant && !m.text.trim().is_empty())
    {
        let _ = writeln!(out, "## Latest progress");
        let _ = writeln!(out, "{}\n", clip(&last_reply.text, 800));
    }

    if let Some(checks) = chat.messages.iter().rev().find_map(|m| m.checks.as_ref()) {
        let status = match checks.status {
            CheckStatus::Running => "running",
            CheckStatus::Passed => "passed",
            CheckStatus::Failed => "failed",
            CheckStatus::TimedOut => "timed out",
            CheckStatus::NotRun => "not run",
        };
        let _ = writeln!(out, "## Verification");
        match &checks.command {
            Some(cmd) => {
                let _ = writeln!(out, "- `{cmd}`: {status}\n");
            }
            None => {
                let _ = writeln!(out, "- Checks: {status}\n");
            }
        }
    }

    if let Some(err) = chat.messages.iter().rev().find_map(|m| m.error.as_deref()) {
        let _ = writeln!(out, "## Outstanding issue");
        let _ = writeln!(out, "{}\n", clip(err, 400));
    }

    let _ = writeln!(out, "## Remaining work");
    let _ = writeln!(out, "Continue from the state above and verify all changes.");
    out
}
