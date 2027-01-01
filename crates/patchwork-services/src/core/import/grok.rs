//! Grok Build's own conversations: `~/.grok/sessions/<encoded-cwd>/<session-id>/`.
//!
//! `summary.json` names the session's folder, title, model and creation time; `updates.jsonl`
//! holds the ACP session updates each turn produced, which is where the conversation text is.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use serde_json::Value;

use super::sessions::{ScanMode, push_merged, user_marker};
use super::{Session, SessionMessage, ilog};
use crate::core::chats::Role;
use crate::core::provider::AgentKind;
use crate::core::system::time::parse_rfc3339_ms;

/// Grok's sessions under its home folder.
pub(super) fn sessions(mode: &ScanMode<'_>) -> Vec<Session> {
    let Some(home) = crate::providers::grok::home() else {
        ilog!("Grok: no home folder");
        return vec![];
    };
    let root = home.join("sessions");
    ilog!(
        "Grok: reading {} (exists: {})",
        root.display(),
        root.is_dir()
    );
    let mut out = Vec::new();
    for group in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let group = group.path();
        if !group.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&group).into_iter().flatten().flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            if let Some(session) = read_session(&dir, mode) {
                out.push(session);
            }
        }
    }
    out
}

fn read_session(dir: &Path, mode: &ScanMode<'_>) -> Option<Session> {
    let summary: Value = std::fs::read_to_string(dir.join("summary.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())?;
    let id = summary["info"]["id"]
        .as_str()
        .or_else(|| dir.file_name().and_then(|name| name.to_str()))?;
    let safe = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !safe {
        ilog!("Grok: skipped {id:?}: not a session id");
        return None;
    }
    let cwd = summary["info"]["cwd"].as_str().unwrap_or_default().trim();
    if cwd.is_empty() {
        ilog!("Grok: skipped {id}: no folder recorded for it");
        return None;
    }
    let subagent = summary["session_kind"].as_str() == Some("subagent");
    if subagent && mode.skips_subagents() {
        return None;
    }
    if mode.skip_session(subagent, AgentKind::Grok, id, cwd, false) {
        return None;
    }
    let created_at = summary["created_at"]
        .as_str()
        .and_then(parse_rfc3339_ms)
        .unwrap_or(0);
    let path = dir.join("updates.jsonl");
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(e) => {
            ilog!("Grok: skipped {id}: couldn't read its updates: {e}");
            return None;
        }
    };
    let messages = if mode.is_count_only() {
        match has_user_message(BufReader::new(file)) {
            Ok(true) => user_marker(),
            Ok(false) => Vec::new(),
            Err(e) => {
                ilog!("Grok: skipped {id}: couldn't read its updates: {e}");
                return None;
            }
        }
    } else {
        parse_updates(BufReader::new(file), created_at)
    };
    let title = summary["generated_title"]
        .as_str()
        .or_else(|| summary["session_summary"].as_str())
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(String::from);
    Some(Session {
        agent: AgentKind::Grok,
        session_id: id.to_string(),
        imported: false,
        cwd: cwd.to_string(),
        title,
        model: summary["current_model_id"]
            .as_str()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(String::from),
        created_at,
        messages,
        subagent,
    })
}

/// Whether the session's updates hold any user message text.
fn has_user_message(mut reader: impl BufRead) -> std::io::Result<bool> {
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(false);
        }
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(text) = chunk_text(&value, "user_message_chunk")
            && !text.trim().is_empty()
        {
            return Ok(true);
        }
    }
}

/// Reads the conversation's text from its update stream.
fn parse_updates(reader: impl BufRead, fallback_at: u64) -> Vec<SessionMessage> {
    let mut messages = Vec::new();
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(text) = chunk_text(&value, "user_message_chunk") {
            push_merged(
                &mut messages,
                Role::User,
                &text,
                timestamp_ms(&value, fallback_at),
            );
        } else if let Some(text) = chunk_text(&value, "agent_message_chunk") {
            push_merged(
                &mut messages,
                Role::Assistant,
                &text,
                timestamp_ms(&value, fallback_at),
            );
        }
    }
    messages
}

/// The text of a `user_message_chunk` or `agent_message_chunk` line.
fn chunk_text(line: &Value, kind: &str) -> Option<String> {
    let params = line.get("params")?;
    let update = params.get("update")?;
    if update["sessionUpdate"].as_str() != Some(kind) {
        return None;
    }
    let content = &update["content"];
    if content["type"].as_str() != Some("text") {
        return None;
    }
    content["text"].as_str().map(String::from)
}

fn timestamp_ms(line: &Value, fallback: u64) -> u64 {
    line["timestamp_us"]
        .as_u64()
        .map(|micros| micros / 1_000)
        .or_else(|| line["timestamp"].as_u64().map(|seconds| seconds * 1_000))
        .unwrap_or(fallback)
}
