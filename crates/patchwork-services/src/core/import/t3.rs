//! T3 Code chats, from its SQLite state (`~/.t3/userdata/statev2.sqlite`).
//!
//! T3 runs the same agent CLIs, and records each chat's native Claude session
//! or Codex chat id, so imported chats resume the original conversation.
//! The database is only ever opened read-only.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OpenFlags, params};
use serde::Deserialize;
use serde_json::Value;

use super::sessions::{ScanMode, user_marker};
use super::{Session, SessionMessage, ilog, lenient_string, push_merged};
use crate::core::chats::Role;
use crate::core::provider::AgentKind;
use crate::core::system::time::parse_rfc3339_ms;

pub(super) fn sessions(mode: &ScanMode<'_>) -> Vec<Session> {
    let Some(path) = crate::core::system::files::paths::home_dir()
        .map(|h| h.join(".t3/userdata/statev2.sqlite"))
    else {
        ilog!("T3: no home folder");
        return vec![];
    };
    ilog!(
        "T3: reading {} (exists: {})",
        path.display(),
        path.is_file()
    );
    if !path.is_file() {
        return vec![];
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(path, flags)
        .and_then(|conn| read(&conn, mode))
        .unwrap_or_else(|e| {
            log::warn!(error:% = e; "couldn't read T3 Code threads: {{error}}");
            ilog!("T3: couldn't read the database: {e}");
            vec![]
        })
}

/// T3's provider names for the agents Patchwork can resume.
fn agent_of(provider: &str) -> Option<AgentKind> {
    match provider {
        "claudeAgent" => Some(AgentKind::Claude),
        "codex" => Some(AgentKind::Codex),
        _ => None,
    }
}

struct ThreadRow {
    chat_id: String,
    title: Option<String>,
    provider: String,
    agent: AgentKind,
    created_at: u64,
    cwd: String,
    model: Option<String>,
}

fn json_id_list<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    let ids: Vec<&str> = ids.into_iter().collect();
    serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into())
}

fn read(conn: &Connection, mode: &ScanMode<'_>) -> rusqlite::Result<Vec<Session>> {
    let mut chats = conn.prepare(
        "SELECT t.thread_id, t.title, t.default_provider, t.created_at, p.workspace_root,
                t.payload_json
         FROM orchestration_v2_projection_threads t
         JOIN projection_projects p ON p.project_id = t.project_id
         WHERE t.deleted_at IS NULL AND t.archived_at IS NULL",
    )?;
    let rows = chats.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;

    let mut threads = Vec::new();
    for row in rows {
        let (chat_id, title, provider, created, root, payload) = row?;
        let Some(agent) = agent_of(&provider) else {
            ilog!("T3: skipped {chat_id}: provider {provider} can't be resumed");
            continue;
        };
        let payload: Value = serde_json::from_str(&payload).unwrap_or_default();
        if payload["lineage"]["relationshipToParent"] == "subagent" {
            continue;
        }
        // A chat run in a T3 worktree resumes from that worktree.
        let cwd = payload["worktreePath"].as_str().map_or(root, String::from);
        if mode.is_own_chat(false, &cwd) {
            continue;
        }
        threads.push(ThreadRow {
            chat_id,
            title: Some(title).filter(|t| t != "New thread"),
            provider,
            agent,
            created_at: parse_rfc3339_ms(&created).unwrap_or(0),
            cwd,
            model: payload["modelSelection"]["model"]
                .as_str()
                .map(String::from),
        });
    }
    if threads.is_empty() {
        return Ok(vec![]);
    }

    // The native session id is what lets a follow-up resume the conversation.
    // Walk rows in `updated_at DESC` order per thread and take the first with a native id.
    let mut native_ids = native_session_ids(conn, &threads)?;
    let mut ready = Vec::with_capacity(threads.len());
    for thread in threads {
        let Some(session_id) = native_ids.remove(&thread.chat_id) else {
            ilog!("T3: skipped {}: no native session id", thread.chat_id);
            continue;
        };
        if mode.skip_session(false, thread.agent, &session_id, &thread.cwd, false) {
            continue;
        }
        ready.push((thread, session_id));
    }
    if ready.is_empty() {
        return Ok(vec![]);
    }

    if mode.is_count_only() {
        let has_user = threads_with_user(conn, &ready)?;
        return Ok(ready
            .into_iter()
            .map(|(thread, session_id)| {
                let messages = if has_user.contains(&thread.chat_id) {
                    user_marker()
                } else {
                    Vec::new()
                };
                Session {
                    agent: thread.agent,
                    session_id,
                    imported: false,
                    cwd: thread.cwd,
                    title: thread.title,
                    model: thread.model,
                    created_at: thread.created_at,
                    messages,
                    subagent: false,
                }
            })
            .collect());
    }

    let mut msgs_by_thread = thread_messages(conn, &ready)?;
    Ok(ready
        .into_iter()
        .map(|(thread, session_id)| {
            let messages = msgs_by_thread.remove(&thread.chat_id).unwrap_or_default();
            Session {
                agent: thread.agent,
                session_id,
                imported: false,
                cwd: thread.cwd,
                title: thread.title,
                model: thread.model,
                created_at: thread.created_at,
                messages,
                subagent: false,
            }
        })
        .collect())
}

fn native_session_ids(
    conn: &Connection,
    threads: &[ThreadRow],
) -> rusqlite::Result<HashMap<String, String>> {
    let ids_json = json_id_list(threads.iter().map(|t| t.chat_id.as_str()));
    let wanted_provider: HashMap<&str, &str> = threads
        .iter()
        .map(|t| (t.chat_id.as_str(), t.provider.as_str()))
        .collect();
    let mut stmt = conn.prepare(
        "SELECT thread_id, provider, payload_json
         FROM orchestration_v2_projection_provider_threads
         WHERE thread_id IN (SELECT value FROM json_each(?1))
         ORDER BY thread_id, updated_at DESC",
    )?;
    let rows = stmt.query_map(params![ids_json], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut native_ids: HashMap<String, String> = HashMap::new();
    for row in rows {
        let (thread_id, provider, payload) = row?;
        if wanted_provider.get(thread_id.as_str()) != Some(&provider.as_str()) {
            continue;
        }
        if native_ids.contains_key(&thread_id) {
            continue;
        }
        let Some(payload) = payload else {
            continue;
        };
        if let Ok(p) = serde_json::from_str::<Value>(&payload)
            && let Some(id) = p["nativeThreadRef"]["nativeId"].as_str()
        {
            native_ids.insert(thread_id, id.to_string());
        }
    }
    Ok(native_ids)
}

#[derive(Deserialize)]
struct T3MessageText {
    #[serde(default, deserialize_with = "lenient_string")]
    text: Option<String>,
}

/// Unsorted `CountOnly` check: reads only non-streaming `user` messages and trims in Rust.
fn threads_with_user(
    conn: &Connection,
    ready: &[(ThreadRow, String)],
) -> rusqlite::Result<HashSet<String>> {
    let ids_json = json_id_list(ready.iter().map(|(t, _)| t.chat_id.as_str()));
    let mut stmt = conn.prepare(
        "SELECT thread_id, payload_json
         FROM orchestration_v2_projection_messages
         WHERE thread_id IN (SELECT value FROM json_each(?1))
           AND streaming = 0
           AND role = 'user'",
    )?;
    let rows = stmt.query_map(params![ids_json], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut has_user = HashSet::new();
    for row in rows {
        let (thread_id, payload) = row?;
        if has_user.contains(&thread_id) {
            continue;
        }
        if let Ok(msg) = serde_json::from_str::<T3MessageText>(&payload)
            && msg.text.as_deref().is_some_and(|t| !t.trim().is_empty())
        {
            has_user.insert(thread_id);
        }
    }
    Ok(has_user)
}

fn thread_messages(
    conn: &Connection,
    ready: &[(ThreadRow, String)],
) -> rusqlite::Result<HashMap<String, Vec<SessionMessage>>> {
    let ids_json = json_id_list(ready.iter().map(|(t, _)| t.chat_id.as_str()));
    let created_by_thread: HashMap<&str, u64> = ready
        .iter()
        .map(|(t, _)| (t.chat_id.as_str(), t.created_at))
        .collect();
    let mut stmt = conn.prepare(
        "SELECT thread_id, role, payload_json
         FROM orchestration_v2_projection_messages
         WHERE thread_id IN (SELECT value FROM json_each(?1))
           AND streaming = 0
           AND role IN ('user', 'assistant')
         ORDER BY thread_id, created_at",
    )?;
    let rows = stmt.query_map(params![ids_json], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    let mut out: HashMap<String, Vec<SessionMessage>> = HashMap::new();
    let mut cur_thread: Option<String> = None;
    let mut cur_msgs: Vec<SessionMessage> = Vec::new();
    let mut cur_created_at = 0u64;
    for row in rows {
        let (thread_id, role, payload) = row?;
        if cur_thread.as_deref() != Some(thread_id.as_str()) {
            if let Some(prev) = cur_thread.take()
                && !cur_msgs.is_empty()
            {
                out.insert(prev, std::mem::take(&mut cur_msgs));
            }
            cur_created_at = created_by_thread
                .get(thread_id.as_str())
                .copied()
                .unwrap_or(0);
            cur_thread = Some(thread_id);
        }
        let role = match role.as_str() {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            _ => continue,
        };
        let m: Value = serde_json::from_str(&payload).unwrap_or_default();
        let at = m["createdAt"]
            .as_str()
            .and_then(parse_rfc3339_ms)
            .unwrap_or(cur_created_at);
        let text = m["text"].as_str().unwrap_or_default();
        push_merged(&mut cur_msgs, role, text, at);
    }
    if let Some(prev) = cur_thread
        && !cur_msgs.is_empty()
    {
        out.insert(prev, cur_msgs);
    }
    Ok(out)
}
