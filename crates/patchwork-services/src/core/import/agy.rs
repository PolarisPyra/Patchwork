//! agy's own conversations, the ones `agy` and `agy acp` resume. Its index,
//! `~/.gemini/antigravity-cli/conversation_summaries.db`, names each conversation's title,
//! folders and parent; `brain/<id>/.system_generated/logs/transcript.jsonl` holds its steps.
//!
//! The index is only ever opened read-only.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use url::Url;

use super::sessions::{ScanMode, user_marker};
use super::{Session, SessionMessage, ilog, lenient_string, push_merged};
use crate::core::chats::Role;
use crate::core::provider::{self, AgentKind};
use crate::core::system::time::parse_rfc3339_ms;

/// The agy profile `agy` and `agy acp` keep their conversations in.
const PROFILE: &str = "antigravity-cli";

/// Where a conversation's transcript is, under its folder in `brain/`.
const TRANSCRIPT: &str = ".system_generated/logs/transcript.jsonl";

/// The tags agy wraps the user's own words in, among the context it adds to each message.
const REQUEST_OPEN: &str = "<USER_REQUEST>";
const REQUEST_CLOSE: &str = "</USER_REQUEST>";

/// One conversation in agy's index.
struct Summary {
    id: String,
    title: String,
    /// JSON array of the `file://` URIs of the conversation's folders.
    workspaces: String,
    /// The conversation that started this one as a sub agent or swarm worker; empty if none.
    parent: String,
}

pub(super) fn sessions(mode: &ScanMode<'_>) -> Vec<Session> {
    let Some(dir) = provider::antigravity::home().map(|h| h.join(PROFILE)) else {
        ilog!("agy: no home folder");
        return vec![];
    };
    let index = dir.join("conversation_summaries.db");
    ilog!(
        "agy: reading {} (exists: {})",
        index.display(),
        index.is_file()
    );
    if !index.is_file() {
        return vec![];
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let summaries = Connection::open_with_flags(&index, flags)
        .and_then(|conn| read(&conn))
        .unwrap_or_else(|e| {
            log::warn!(error:% = e; "couldn't read agy's conversation index: {{error}}");
            ilog!("agy: couldn't read the index: {e}");
            vec![]
        });
    let brain = dir.join("brain");
    summaries
        .into_iter()
        .filter_map(|s| session(&brain, s, mode))
        .collect()
}

fn read(conn: &Connection) -> rusqlite::Result<Vec<Summary>> {
    let mut stmt = conn.prepare(
        "SELECT conversation_id, title, workspace_uris, parent_conversation_id
         FROM conversation_summaries WHERE step_count > 0",
    )?;
    stmt.query_map([], |row| {
        Ok(Summary {
            id: row.get(0)?,
            title: row.get(1)?,
            workspaces: row.get(2)?,
            parent: row.get(3)?,
        })
    })?
    .collect()
}

fn session(brain: &Path, summary: Summary, mode: &ScanMode<'_>) -> Option<Session> {
    // The id becomes a path segment, so it must not be able to climb out of `brain/`.
    let safe = !summary.id.is_empty()
        && summary
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !safe {
        ilog!("agy: skipped {:?}: not a conversation id", summary.id);
        return None;
    }
    let subagent = !summary.parent.is_empty();
    if subagent && mode.skips_subagents() {
        return None;
    }
    let Some(cwd) = folder(&summary.workspaces) else {
        ilog!("agy: skipped {}: no folder recorded for it", summary.id);
        return None;
    };
    if mode.skip_session(subagent, AgentKind::Antigravity, &summary.id, &cwd, false) {
        return None;
    }
    let path = brain.join(&summary.id).join(TRANSCRIPT);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(e) => {
            ilog!(
                "agy: skipped {}: couldn't read its transcript: {e}",
                summary.id
            );
            return None;
        }
    };
    let (messages, created_at) = if mode.is_count_only() {
        match transcript_has_user(BufReader::new(file)) {
            Ok(true) => (user_marker(), 0),
            Ok(false) => (Vec::new(), 0),
            Err(e) => {
                ilog!(
                    "agy: skipped {}: couldn't read its transcript: {e}",
                    summary.id
                );
                return None;
            }
        }
    } else {
        match parse_transcript(BufReader::new(file)) {
            Ok(parsed) => parsed,
            Err(e) => {
                ilog!(
                    "agy: skipped {}: couldn't read its transcript: {e}",
                    summary.id
                );
                return None;
            }
        }
    };
    Some(Session {
        agent: AgentKind::Antigravity,
        subagent,
        session_id: summary.id,
        imported: false,
        cwd,
        title: Some(summary.title).filter(|t| !t.trim().is_empty()),
        model: None,
        created_at,
        messages,
    })
}

/// The conversation's folder: the first of its workspaces, which is the one agy was started in.
fn folder(workspaces: &str) -> Option<String> {
    let uris: Vec<String> = serde_json::from_str(workspaces).ok()?;
    uris.iter()
        .filter_map(|uri| Url::parse(uri).ok()?.to_file_path().ok())
        .map(|path| path.to_string_lossy().into_owned())
        .next()
}

#[derive(Deserialize)]
struct AgyTimestamp {
    #[serde(default, deserialize_with = "lenient_string")]
    created_at: Option<String>,
}

#[derive(Deserialize)]
struct AgyRecord {
    #[serde(default, deserialize_with = "lenient_string")]
    created_at: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    source: Option<String>,
    #[serde(default, rename = "type", deserialize_with = "lenient_string")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "lenient_string")]
    content: Option<String>,
}

/// Stops at the first non-empty user request so `scan_imports` does not read the whole transcript.
fn transcript_has_user(mut reader: impl BufRead) -> std::io::Result<bool> {
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(false);
        }
        if !line.contains("\"USER_EXPLICIT\"")
            || !line.contains("\"USER_INPUT\"")
            || !line.contains(REQUEST_OPEN)
        {
            continue;
        }
        let Ok(record) = serde_json::from_str::<AgyRecord>(&line) else {
            continue;
        };
        if record.source.as_deref() == Some("USER_EXPLICIT")
            && record.kind.as_deref() == Some("USER_INPUT")
            && record
                .content
                .as_deref()
                .and_then(user_request)
                .is_some_and(|r| !r.trim().is_empty())
        {
            return Ok(true);
        }
    }
}

/// The user's requests and the model's replies, and when the conversation started.
fn parse_transcript(mut reader: impl BufRead) -> std::io::Result<(Vec<SessionMessage>, u64)> {
    let mut messages = Vec::new();
    let mut started = None;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let is_message = (line.contains("\"USER_EXPLICIT\"") && line.contains("\"USER_INPUT\""))
            || (line.contains("\"MODEL\"") && line.contains("\"PLANNER_RESPONSE\""));
        if !is_message {
            if started.is_none()
                && line.contains("\"created_at\"")
                && let Ok(ts) = serde_json::from_str::<AgyTimestamp>(&line)
            {
                started = ts.created_at.as_deref().and_then(parse_rfc3339_ms);
            }
            continue;
        }
        let Ok(record) = serde_json::from_str::<AgyRecord>(&line) else {
            continue;
        };
        let at = record.created_at.as_deref().and_then(parse_rfc3339_ms);
        started = started.or(at);
        let at = at.or(started).unwrap_or(0);
        let Some(content) = record.content.as_deref() else {
            continue;
        };
        match (record.source.as_deref(), record.kind.as_deref()) {
            (Some("USER_EXPLICIT"), Some("USER_INPUT")) => {
                if let Some(request) = user_request(content) {
                    push_merged(&mut messages, Role::User, request, at);
                }
            }
            (Some("MODEL"), Some("PLANNER_RESPONSE")) => {
                push_merged(&mut messages, Role::Assistant, content, at);
            }
            _ => {}
        }
    }
    Ok((messages, started.unwrap_or(0)))
}

/// What the user typed, without the context agy adds around it.
fn user_request(content: &str) -> Option<&str> {
    let start = content.find(REQUEST_OPEN)? + REQUEST_OPEN.len();
    let rest = &content[start..];
    Some(rest.find(REQUEST_CLOSE).map_or(rest, |end| &rest[..end]))
}
