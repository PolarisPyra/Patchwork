//! OpenCode sessions, from its SQLite database (`~/.local/share/opencode/opencode.db`, and
//! `opencode-v1.db` beside it when Patchwork runs 1.x on a database of its own): the 1.x
//! `session`/`message`/`part` tables and the 2.x `session_v2`/`session_message` tables.
//!
//! OpenCode is not an agent Patchwork runs, so these conversations cannot be resumed. They are
//! imported as transcripts, which the first turn of the chat sends to the agent as context.
//! The database is only ever opened read-only.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{Connection, OpenFlags, params};
use serde_json::Value;

use super::{Session, SessionMessage, ilog, push_merged};
use crate::core::chats::Role;
use crate::core::provider::{AgentKind, opencode};

pub fn sessions(agent: AgentKind) -> Vec<Session> {
    let Some(dir) = opencode::data_dir() else {
        ilog!("OpenCode: no home folder");
        return vec![];
    };
    // The shared database, then the one Patchwork gives OpenCode 1.x when 2.x has taken that.
    [opencode::SHARED_DATABASE, opencode::V1_DATABASE]
        .into_iter()
        .flat_map(|name| sessions_in(&dir.join(name), agent))
        .collect()
}

fn sessions_in(path: &Path, agent: AgentKind) -> Vec<Session> {
    ilog!(
        "OpenCode: reading {} (exists: {})",
        path.display(),
        path.is_file()
    );
    if !path.is_file() {
        return vec![];
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(path, flags)
        .and_then(|conn| read(&conn, agent))
        .unwrap_or_else(|e| {
            log::warn!(error:% = e; "couldn't read OpenCode sessions: {{error}}");
            ilog!("OpenCode: couldn't read the database: {e}");
            vec![]
        })
}

struct SessionRow {
    id: String,
    title: Option<String>,
    cwd: String,
    created: i64,
    subagent: bool,
}

fn read(conn: &Connection, agent: AgentKind) -> rusqlite::Result<Vec<Session>> {
    let tables = existing_tables(conn)?;
    let legacy = tables.contains("session");
    let v2 = tables.contains("session_v2");
    // OpenCode 2.x keeps sessions in `session_v2`, and only some of them also in `session`.
    let query = match (legacy, v2) {
        (true, true) => {
            "SELECT id, title, directory, time_created, parent_id IS NOT NULL
             FROM session WHERE time_archived IS NULL
             UNION ALL
             SELECT id, title, directory, time_created, parent_id IS NOT NULL
             FROM session_v2 WHERE time_archived IS NULL AND id NOT IN (SELECT id FROM session)"
        }
        (true, false) => {
            "SELECT id, title, directory, time_created, parent_id IS NOT NULL
             FROM session WHERE time_archived IS NULL"
        }
        (false, true) => {
            "SELECT id, title, directory, time_created, parent_id IS NOT NULL
             FROM session_v2 WHERE time_archived IS NULL"
        }
        (false, false) => {
            ilog!("OpenCode: no session or session_v2 table");
            return Ok(vec![]);
        }
    };
    let v2_messages = tables.contains("session_message");
    let legacy_messages = tables.contains("message") && tables.contains("part");
    ilog!(
        "OpenCode: tables: session {legacy}, session_v2 {v2}, message/part {legacy_messages}, session_message {v2_messages}"
    );
    let mut sessions = conn.prepare(query)?;
    let session_rows: Vec<SessionRow> = sessions
        .query_map([], |r| {
            Ok(SessionRow {
                id: r.get(0)?,
                title: r.get(1)?,
                cwd: r.get(2)?,
                created: r.get(3)?,
                subagent: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    if session_rows.is_empty() {
        return Ok(vec![]);
    }

    let mut v2_by_session = if v2_messages {
        v2_session_messages(conn, session_rows.iter().map(|s| s.id.as_str()))?
    } else {
        HashMap::new()
    };

    // Per-session fallback: only query 1.x tables for sessions with no visible 2.x messages.
    let legacy_ids: Vec<&str> = session_rows
        .iter()
        .filter(|s| v2_by_session.get(&s.id).is_none_or(Vec::is_empty))
        .map(|s| s.id.as_str())
        .collect();
    let mut legacy_by_session = if legacy_messages && !legacy_ids.is_empty() {
        legacy_session_messages(conn, legacy_ids)?
    } else {
        HashMap::new()
    };

    Ok(session_rows
        .into_iter()
        .map(|s| {
            let mut messages = v2_by_session.remove(&s.id).unwrap_or_default();
            let mut from = "session_message";
            if messages.is_empty() && legacy_messages {
                messages = legacy_by_session.remove(&s.id).unwrap_or_default();
                from = "message/part";
            }
            ilog!(
                "OpenCode: {} ({}): {} messages from {from}",
                s.id,
                s.cwd,
                messages.len()
            );
            Session {
                agent,
                session_id: s.id,
                imported: true,
                cwd: s.cwd,
                title: s.title,
                model: None,
                created_at: s.created as u64,
                messages,
                subagent: s.subagent,
            }
        })
        .collect())
}

fn existing_tables(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master
         WHERE type = 'table'
           AND name IN ('session', 'session_v2', 'session_message', 'message', 'part')",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

fn json_id_list<'a>(ids: impl IntoIterator<Item = &'a str>) -> String {
    let ids: Vec<&str> = ids.into_iter().collect();
    serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into())
}

/// 2.x sessions' visible text, in order: user prompts and the text the assistant wrote.
/// Tool calls, reasoning, compaction summaries and harness-added messages are left out.
fn v2_session_messages<'a>(
    conn: &Connection,
    session_ids: impl IntoIterator<Item = &'a str>,
) -> rusqlite::Result<HashMap<String, Vec<SessionMessage>>> {
    let ids_json = json_id_list(session_ids);
    let mut stmt = conn.prepare(
        "SELECT session_id, type, data, time_created
         FROM session_message
         WHERE session_id IN (SELECT value FROM json_each(?1))
           AND type IN ('user', 'assistant')
         ORDER BY session_id, seq",
    )?;
    let rows = stmt.query_map(params![ids_json], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
        ))
    })?;
    let mut out: HashMap<String, Vec<SessionMessage>> = HashMap::new();
    let mut cur_session: Option<String> = None;
    let mut cur_msgs: Vec<SessionMessage> = Vec::new();
    for row in rows {
        let (session_id, kind, data, at) = row?;
        if cur_session.as_deref() != Some(session_id.as_str()) {
            if let Some(prev) = cur_session.take()
                && !cur_msgs.is_empty()
            {
                out.insert(prev, std::mem::take(&mut cur_msgs));
            }
            cur_session = Some(session_id);
        }
        let Ok(info) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let (role, text) = if kind == "user" {
            (
                Role::User,
                info["text"].as_str().unwrap_or_default().to_string(),
            )
        } else {
            let texts: Vec<&str> = info["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|c| c["type"] == "text")
                .filter_map(|c| c["text"].as_str())
                .collect();
            (Role::Assistant, texts.join("\n\n"))
        };
        push_merged(&mut cur_msgs, role, &text, at as u64);
    }
    if let Some(prev) = cur_session
        && !cur_msgs.is_empty()
    {
        out.insert(prev, cur_msgs);
    }
    Ok(out)
}

/// 1.x sessions' visible text, in order. Tool calls, reasoning and the instructions a harness
/// adds (marked synthetic) are left out in SQL before sorting so large tool outputs are never
/// buffered in memory.
fn legacy_session_messages<'a>(
    conn: &Connection,
    session_ids: impl IntoIterator<Item = &'a str>,
) -> rusqlite::Result<HashMap<String, Vec<SessionMessage>>> {
    let ids_json = json_id_list(session_ids);
    let mut stmt = conn.prepare(
        "SELECT m.session_id, m.id,
                CASE WHEN json_valid(m.data) THEN json_extract(m.data, '$.role') END,
                m.time_created,
                p.data
         FROM message m
         JOIN part p ON p.message_id = m.id
         WHERE m.session_id IN (SELECT value FROM json_each(?1))
           AND CASE WHEN json_valid(m.data) THEN json_extract(m.data, '$.role') END IN ('user', 'assistant')
           AND CASE WHEN json_valid(p.data) THEN
                 CASE WHEN json_extract(p.data, '$.type') = 'text' THEN
                   json_type(p.data, '$.synthetic') IS NOT 'true'
                   AND json_type(p.data, '$.ignored') IS NOT 'true'
                   AND json_type(p.data, '$.text') = 'text'
                 END
               END = 1
         ORDER BY m.session_id, m.time_created, m.id, p.time_created, p.id",
    )?;
    let rows = stmt.query_map(params![ids_json], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut out: HashMap<String, Vec<SessionMessage>> = HashMap::new();
    let mut cur_session: Option<String> = None;
    let mut cur_msgs: Vec<SessionMessage> = Vec::new();
    let mut active_msg: Option<(String, Role, u64, Vec<String>)> = None;

    let flush_msg = |msgs: &mut Vec<SessionMessage>,
                     active: &mut Option<(String, Role, u64, Vec<String>)>| {
        if let Some((_, role, at, texts)) = active.take() {
            push_merged(msgs, role, &texts.join("\n\n"), at);
        }
    };

    for row in rows {
        let (session_id, msg_id, role_str, at, part_data) = row?;
        let role = match role_str.as_str() {
            "user" => Role::User,
            "assistant" => Role::Assistant,
            _ => continue,
        };
        let Ok(p) = serde_json::from_str::<Value>(&part_data) else {
            continue;
        };
        if p["type"] != "text" || p["synthetic"] == true || p["ignored"] == true {
            continue;
        }
        let Some(text) = p["text"].as_str() else {
            continue;
        };

        if cur_session.as_deref() != Some(session_id.as_str()) {
            flush_msg(&mut cur_msgs, &mut active_msg);
            if let Some(prev) = cur_session.take()
                && !cur_msgs.is_empty()
            {
                out.insert(prev, std::mem::take(&mut cur_msgs));
            }
            cur_session = Some(session_id);
        }

        match &mut active_msg {
            Some((active_id, _, _, texts)) if *active_id == msg_id => {
                texts.push(text.to_string());
            }
            _ => {
                flush_msg(&mut cur_msgs, &mut active_msg);
                active_msg = Some((msg_id, role, at as u64, vec![text.to_string()]));
            }
        }
    }
    flush_msg(&mut cur_msgs, &mut active_msg);
    if let Some(prev) = cur_session
        && !cur_msgs.is_empty()
    {
        out.insert(prev, cur_msgs);
    }
    Ok(out)
}
