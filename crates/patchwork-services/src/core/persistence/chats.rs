//! The `chats`, `messages` and `folders` tables.

use std::sync::Arc;
use std::collections::HashMap;

use rusqlite::{Connection, Transaction, params};

use super::{dec, enc, from_json, json};
use crate::core::projects::Folder;
use crate::core::chats::{Message, Chat, ToolCall};

/// What tool calls returned, by message id and then call id.
pub(super) type Outputs = HashMap<String, HashMap<String, String>>;

pub(super) fn save_chat_row(tx: &Transaction, t: &Chat) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO chats
             (id, project_id, title, agent, model, session_id, created_at, access_mode, goal,
              position, folder_id, effort, archived_at, parent, slash_commands, imported_from,
              context_pending, role, role_pending)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                 ?19)
         ON CONFLICT (id) DO UPDATE SET project_id = excluded.project_id,
             title = excluded.title, agent = excluded.agent, model = excluded.model,
             session_id = excluded.session_id, access_mode = excluded.access_mode,
             goal = excluded.goal, effort = excluded.effort, archived_at = excluded.archived_at,
             parent = excluded.parent,
             slash_commands = excluded.slash_commands, imported_from = excluded.imported_from,
             context_pending = excluded.context_pending, role = excluded.role,
             role_pending = excluded.role_pending",
        params![
            t.id,
            t.project_id,
            t.title,
            enc(&t.agent),
            t.model,
            t.session_id,
            t.created_at,
            enc(&t.access_mode),
            t.goal.as_ref().map(json),
            t.position,
            t.folder_id,
            t.effort,
            t.archived_at,
            t.parent.as_ref().map(json),
            json(&t.slash_commands),
            t.imported_from,
            t.context_pending,
            t.role,
            t.role_pending
        ],
    )?;
    // Kept in `app_state` rather than columns of their own, so the schema stays the same and a
    // build without these settings can still open the database.
    let window = t.compact_window.map(|w| w.to_string());
    save_state(tx, &compact_window_key(&t.id), window)?;
    save_state(tx, &background_key(&t.id), t.background.as_ref().map(json))?;
    save_state(tx, &favorite_key(&t.id), t.favorite.then(|| "1".into()))?;
    save_state(tx, &pinned_key(&t.id), t.pinned.then(|| "1".into()))?;
    save_state(tx, &unread_key(&t.id), t.unread.then(|| "1".into()))?;
    let changes = (!t.model_changes.is_empty()).then(|| json(&t.model_changes));
    save_state(tx, &model_changes_key(&t.id), changes)?;
    Ok(())
}

/// Stores `value` under `key` in `app_state`, or forgets the key for None.
fn save_state(tx: &Transaction, key: &str, value: Option<String>) -> rusqlite::Result<()> {
    match value {
        Some(value) => tx.execute(
            "INSERT INTO app_state (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?,
        None => tx.execute("DELETE FROM app_state WHERE key = ?1", [key])?,
    };
    Ok(())
}

/// The `app_state` key of a chat's compact window.
fn compact_window_key(chat_id: &str) -> String {
    format!("compact-window:{chat_id}")
}

/// The `app_state` key of a chat's own background.
fn background_key(chat_id: &str) -> String {
    format!("chat-background:{chat_id}")
}

/// The `app_state` key set while a chat is a favorite.
fn favorite_key(chat_id: &str) -> String {
    format!("favorite:{chat_id}")
}

/// The `app_state` key set while a task is pinned.
fn pinned_key(chat_id: &str) -> String {
    format!("pinned:{chat_id}")
}

/// The `app_state` key set while a chat has a reply not yet seen.
fn unread_key(chat_id: &str) -> String {
    format!("unread:{chat_id}")
}

/// The `app_state` key of where a chat's model or thinking level changed.
fn model_changes_key(chat_id: &str) -> String {
    format!("model-changes:{chat_id}")
}

/// The `app_state` keys of a chat's settings, which go when the chat does.
pub(super) fn chat_state_keys(chat_id: &str) -> [String; 16] {
    [
        // The replies of it that failed on a usage limit and still warn of it.
        format!("limit-failed:{chat_id}"),
        // What orchestration and git keep about its turns: a wait for a usage limit, the agent
        // process of its turn, the goal a closing cut off, and its newest committed reply.
        format!("resume-at:{chat_id}"),
        format!("agent-process:{chat_id}"),
        format!("cut-off-goal:{chat_id}"),
        format!("chat-committed:{chat_id}"),
        // Where its next Claude turn picks its session up after an undo or a fork, which
        // `chats/lifecycle.rs` keeps.
        format!("claude-resume-point:{chat_id}"),
        // Its executor, which `chats/granular.rs` keeps.
        format!("granular:{chat_id}"),
        compact_window_key(chat_id),
        background_key(chat_id),
        favorite_key(chat_id),
        pinned_key(chat_id),
        unread_key(chat_id),
        model_changes_key(chat_id),
        // What became of its goal, which `orchestration/goal/state.rs` keeps.
        format!("dismissed-goal:{chat_id}"),
        format!("held-goal:{chat_id}"),
        // Why its worktree could not be made, which `worktree/` keeps.
        format!("worktree-failed:{chat_id}"),
    ]
}

pub(super) fn save_message(
    tx: &Transaction,
    chat_id: &str,
    position: usize,
    m: &Message,
) -> rusqlite::Result<()> {
    write_message(tx, chat_id, position, &MessageRow::new(m))
}

/// A message as its row is written, with every column already turned into text.
pub(super) struct MessageRow {
    id: String,
    role: String,
    text: String,
    created_at: u64,
    status: String,
    tools: String,
    plan: String,
    files: String,
    error: Option<String>,
    approvals: String,
    attachments: String,
    steer: bool,
    finished_at: Option<u64>,
    usage: Option<String>,
    queued: bool,
    parts: String,
    cut_off: bool,
    refusal: Option<String>,
    turn: Option<String>,
    checks: Option<String>,
    cursor: Option<String>,
    review: Option<String>,
    via: Option<String>,
    background: Option<String>,
    /// Each tool call's id and output, which have rows of their own.
    outputs: Vec<(String, Option<String>)>,
}

impl MessageRow {
    pub(super) fn new(m: &Message) -> Self {
        let mut tools = m.tools.clone();
        let outputs = tools
            .iter_mut()
            .map(|tool| (tool.id.clone(), tool.output.take()))
            .collect();
        Self {
            outputs,
            id: m.id.clone(),
            role: enc(&m.role),
            text: m.text.clone(),
            created_at: m.created_at,
            status: enc(&m.status),
            tools: json(&tools),
            plan: json(&m.plan),
            files: json(&m.files),
            error: m.error.clone(),
            approvals: json(&m.approvals),
            attachments: json(&m.attachments),
            steer: m.steer,
            finished_at: m.finished_at,
            usage: m.usage.as_ref().map(json),
            queued: m.queued,
            parts: json(&m.parts),
            cut_off: m.cut_off,
            refusal: m.refusal.as_ref().map(json),
            turn: m.turn.as_ref().map(json),
            checks: m.checks.as_ref().map(json),
            cursor: m.cursor.clone(),
            review: m.review.as_ref().map(json),
            via: m.via.as_ref().map(json),
            background: (!m.background.is_empty()).then(|| json(&m.background)),
        }
    }

    /// About how many bytes every write of the row costs. The outputs are left out, as one
    /// already saved is not written again.
    pub(super) fn size(&self) -> usize {
        [
            &self.text,
            &self.tools,
            &self.plan,
            &self.files,
            &self.approvals,
            &self.attachments,
            &self.parts,
        ]
        .into_iter()
        .chain(&self.background)
        .chain(&self.turn)
        .map(String::len)
        .sum()
    }
}

pub(super) fn write_message(
    tx: &Transaction,
    chat_id: &str,
    position: usize,
    m: &MessageRow,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO messages
             (id, chat_id, position, role, text, created_at, status, tools, plan, files, error,
              approvals, attachments, steer, finished_at, usage, queued, parts, cut_off, refusal,
              turn, checks, cursor, review, via, background)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                 ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26)
         ON CONFLICT (id) DO UPDATE SET position = excluded.position, text = excluded.text,
             status = excluded.status, tools = excluded.tools, plan = excluded.plan,
             files = excluded.files, error = excluded.error, approvals = excluded.approvals,
             attachments = excluded.attachments, finished_at = excluded.finished_at,
             usage = excluded.usage, steer = excluded.steer, queued = excluded.queued,
             parts = excluded.parts, cut_off = excluded.cut_off, refusal = excluded.refusal,
             turn = excluded.turn, checks = excluded.checks, cursor = excluded.cursor,
             review = excluded.review, via = excluded.via, background = excluded.background",
        params![
            m.id,
            chat_id,
            position,
            m.role,
            m.text,
            m.created_at,
            m.status,
            m.tools,
            m.plan,
            m.files,
            m.error,
            m.approvals,
            m.attachments,
            m.steer,
            m.finished_at,
            m.usage,
            m.queued,
            m.parts,
            m.cut_off,
            m.refusal,
            m.turn,
            m.checks,
            m.cursor,
            m.review,
            m.via,
            m.background
        ],
    )?;
    save_outputs(tx, m)
}

/// Saves the tool outputs of `m`, writing only those that changed.
fn save_outputs(tx: &Transaction, m: &MessageRow) -> rusqlite::Result<()> {
    let mut keep = tx.prepare(
        "INSERT INTO tool_outputs (message_id, tool_id, output) VALUES (?1, ?2, ?3)
         ON CONFLICT (message_id, tool_id) DO UPDATE SET output = excluded.output
         WHERE tool_outputs.output <> excluded.output",
    )?;
    let mut forget =
        tx.prepare("DELETE FROM tool_outputs WHERE message_id = ?1 AND tool_id = ?2")?;
    for (tool_id, output) in &m.outputs {
        match output {
            Some(output) => keep.execute(params![m.id, tool_id, output])?,
            None => forget.execute(params![m.id, tool_id])?,
        };
    }
    Ok(())
}

pub(super) fn load_folders(conn: &Connection) -> rusqlite::Result<Vec<Folder>> {
    let mut stmt =
        conn.prepare("SELECT id, project_id, name, sorted_by FROM folders ORDER BY position")?;
    let folders = stmt
        .query_map([], |r| {
            Ok(Folder {
                id: r.get(0)?,
                project_id: r.get(1)?,
                name: r.get(2)?,
                sorted_by: r.get::<_, Option<String>>(3)?.map(dec).transpose()?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(folders)
}

pub(super) fn load_chats(conn: &Connection) -> rusqlite::Result<Vec<Chat>> {
    let mut stmt = conn.prepare(
        "SELECT id, project_id, title, agent, model, session_id, created_at, access_mode, goal,
                position, folder_id, effort, archived_at, parent, slash_commands, imported_from,
                context_pending, role, role_pending
         FROM chats ORDER BY position",
    )?;
    let mut chats: Vec<Chat> = stmt
        .query_map([], |r| {
            Ok(Chat {
                id: r.get(0)?,
                project_id: r.get(1)?,
                title: r.get(2)?,
                agent: dec(r.get(3)?)?,
                model: r.get(4)?,
                session_id: r.get(5)?,
                created_at: r.get(6)?,
                access_mode: dec(r.get(7)?)?,
                messages: vec![],
                goal: r
                    .get::<_, Option<String>>(8)?
                    .and_then(|g| serde_json::from_str(&g).ok()),
                position: r.get(9)?,
                folder_id: r.get(10)?,
                effort: r.get(11)?,
                compact_window: None,
                background: None,
                archived_at: r.get(12)?,
                parent: r
                    .get::<_, Option<String>>(13)?
                    .and_then(|p| serde_json::from_str(&p).ok()),
                slash_commands: from_json(r.get(14)?),
                imported_from: r.get(15)?,
                context_pending: r.get(16)?,
                role: r.get(17)?,
                role_pending: r.get(18)?,
                favorite: false,
                pinned: false,
                unread: false,
                model_changes: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare(
        "SELECT key, value FROM app_state
         WHERE key LIKE 'compact-window:%' OR key LIKE 'chat-background:%'
            OR key LIKE 'favorite:%' OR key LIKE 'pinned:%' OR key LIKE 'unread:%'
            OR key LIKE 'model-changes:%'",
    )?;
    let state: HashMap<String, String> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for t in &mut chats {
        t.compact_window = state
            .get(&compact_window_key(&t.id))
            .and_then(|w| w.parse().ok());
        t.background = state
            .get(&background_key(&t.id))
            .and_then(|b| serde_json::from_str(b).ok());
        t.favorite = state.contains_key(&favorite_key(&t.id));
        t.pinned = state.contains_key(&pinned_key(&t.id));
        t.unread = state.contains_key(&unread_key(&t.id));
        t.model_changes = state
            .get(&model_changes_key(&t.id))
            .and_then(|c| serde_json::from_str(c).ok())
            .unwrap_or_default();
    }
    let mut stmt = conn.prepare(
        "SELECT id, role, text, created_at, status, tools, plan, files, error, approvals,
                attachments, steer, finished_at, usage, queued, parts, cut_off, refusal, turn,
                checks, cursor, review, via, background
         FROM messages WHERE chat_id = ?1 ORDER BY position",
    )?;
    for t in &mut chats {
        t.messages = stmt
            .query_map([&t.id], |r| {
                Ok(Message {
                    id: r.get(0)?,
                    role: dec(r.get(1)?)?,
                    text: r.get(2)?,
                    created_at: r.get(3)?,
                    status: dec(r.get(4)?)?,
                    tools: from_json(r.get(5)?),
                    plan: from_json(r.get(6)?),
                    files: from_json(r.get(7)?),
                    error: r.get(8)?,
                    approvals: from_json(r.get(9)?),
                    attachments: from_json(r.get(10)?),
                    steer: r.get(11)?,
                    queued: r.get(14)?,
                    // A task still live here was cut off by the app closing; recovery marks it
                    // stopped.
                    background: r
                        .get::<_, Option<String>>(23)?
                        .and_then(|j| serde_json::from_str(&j).ok())
                        .unwrap_or_default(),
                    finished_at: r.get(12)?,
                    usage: r
                        .get::<_, Option<String>>(13)?
                        .and_then(|u| serde_json::from_str(&u).ok()),
                    cut_off: r.get(16)?,
                    refusal: r
                        .get::<_, Option<String>>(17)?
                        .and_then(|j| serde_json::from_str(&j).ok()),
                    parts: from_json(r.get(15)?),
                    turn: r
                        .get::<_, Option<String>>(18)?
                        .and_then(|j| serde_json::from_str(&j).ok()),
                    checks: r
                        .get::<_, Option<String>>(19)?
                        .and_then(|j| serde_json::from_str(&j).ok()),
                    cursor: r.get(20)?,
                    review: r
                        .get::<_, Option<String>>(21)?
                        .and_then(|j| serde_json::from_str(&j).ok()),
                    via: r
                        .get::<_, Option<String>>(22)?
                        .and_then(|j| serde_json::from_str(&j).ok()),
                })
            })?
            .map(|m| {
                m.map(|mut m| {
                    // Outputs are most of a chat's size and only an opened chat shows them;
                    // `load_outputs` reads them back when the chat is first used.
                    m.tools.iter_mut().for_each(|tool| tool.output = None);
                    Arc::new(m)
                })
            })
            .collect::<rusqlite::Result<_>>()?;
    }
    Ok(chats)
}

/// Fills in the tool outputs that `load_chats` left out of `chat`.
///
/// Only calls still without an output take one, so an output set since loading is kept.
pub(super) fn load_outputs(conn: &Connection, chat: &mut Chat) -> rusqlite::Result<()> {
    let saved = read_outputs(conn, &chat.id)?;
    fill_outputs(chat, saved);
    Ok(())
}

/// The saved tool outputs of the chat `chat_id`.
pub(super) fn read_outputs(conn: &Connection, chat_id: &str) -> rusqlite::Result<Outputs> {
    // A message not saved since outputs got rows of their own still has them in its calls.
    let mut stmt = conn.prepare(
        "SELECT id, tools FROM messages WHERE chat_id = ?1 AND instr(tools, '\"output\"') > 0",
    )?;
    let mut outputs: Outputs = stmt
        .query_map([chat_id], |r| {
            let tools: Vec<ToolCall> = from_json(r.get(1)?);
            let outputs = tools
                .into_iter()
                .filter_map(|tool| Some((tool.id, tool.output?)))
                .collect();
            Ok((r.get(0)?, outputs))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare(
        "SELECT o.message_id, o.tool_id, o.output FROM tool_outputs o
         JOIN messages m ON m.id = o.message_id WHERE m.chat_id = ?1",
    )?;
    let mut rows = stmt.query([chat_id])?;
    while let Some(row) = rows.next()? {
        let of_message: &mut HashMap<String, String> = outputs.entry(row.get(0)?).or_default();
        of_message.insert(row.get(1)?, row.get(2)?);
    }
    Ok(outputs)
}

/// Gives the calls in `chat` still without an output theirs from `saved`.
pub(super) fn fill_outputs(chat: &mut Chat, mut saved: Outputs) {
    for message in &mut chat.messages {
        let Some(outputs) = saved.get_mut(&message.id) else {
            continue;
        };
        if !message.tools.iter().any(|t| t.output.is_none()) {
            continue;
        }
        for tool in &mut Arc::make_mut(message).tools {
            if tool.output.is_none() {
                tool.output = outputs.remove(&tool.id);
            }
        }
    }
}
