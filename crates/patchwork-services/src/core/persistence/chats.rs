//! The `chats`, `messages` and `folders` tables.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Weak};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{dec, enc, from_json, json};
use super::store::{decode_list, forget_state, write_state};
use crate::core::projects::Folder;
use crate::core::chats::{
    ApprovalStatus, Chat, CheckStatus, Message, Part, Parts, StepStatus, ToolCall,
};
use patchwork_domain::chats::{ToolCard, app_view};

/// What tool calls returned, by message id and then call id.
type Outputs = HashMap<String, HashMap<String, HeldOutput>>;

/// Which persisted pieces of a [`Chat`] differ between two snapshots.
#[derive(Debug, Clone, Copy, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag tracks one independently persisted table or app_state key"
)]
pub(super) struct ChatRowDiff {
    pub(super) chats_table: bool,
    pub(super) compact_window: bool,
    pub(super) background: bool,
    pub(super) favorite: bool,
    pub(super) pinned: bool,
    pub(super) unread: bool,
    pub(super) model_changes: bool,
    /// Fields written by `INSERT INTO chats` only (updated by dedicated reorder/folder SQL),
    /// tracked so metadata updates still apply them in memory without an unnecessary DB write.
    pub(super) in_memory_only: bool,
}

impl ChatRowDiff {
    pub(super) fn between(before: &Chat, after: &Chat) -> Self {
        // Exhaustive destructuring so any new `Chat` field forces updating this diff.
        let Chat {
            id,
            project_id,
            title,
            agent,
            model,
            access_mode,
            effort,
            compact_window,
            background,
            session_id,
            created_at,
            messages,
            goal,
            position,
            folder_id,
            archived_at,
            parent,
            slash_commands,
            imported_from,
            context_pending,
            role,
            role_pending,
            favorite,
            pinned,
            unread,
            model_changes,
        } = before;
        let _ = messages;
        let chats_table = id != &after.id
            || project_id != &after.project_id
            || title != &after.title
            || agent != &after.agent
            || model != &after.model
            || access_mode != &after.access_mode
            || effort != &after.effort
            || session_id != &after.session_id
            || goal != &after.goal
            || archived_at != &after.archived_at
            || parent != &after.parent
            || slash_commands != &after.slash_commands
            || imported_from != &after.imported_from
            || context_pending != &after.context_pending
            || role != &after.role
            || role_pending != &after.role_pending;
        Self {
            chats_table,
            compact_window: compact_window != &after.compact_window,
            background: background != &after.background,
            favorite: favorite != &after.favorite,
            pinned: pinned != &after.pinned,
            unread: unread != &after.unread,
            model_changes: model_changes != &after.model_changes,
            in_memory_only: created_at != &after.created_at
                || position != &after.position
                || folder_id != &after.folder_id,
        }
    }

    /// Whether any column or `app_state` key persisted by `save_chat_row` changed.
    pub(super) const fn any_persisted(self) -> bool {
        self.chats_table
            || self.compact_window
            || self.background
            || self.favorite
            || self.pinned
            || self.unread
            || self.model_changes
    }

    /// Whether any non-message field on `Chat` changed.
    pub(super) const fn any_metadata(self) -> bool {
        self.any_persisted() || self.in_memory_only
    }
}

pub(super) fn save_chat_row(
    tx: &Transaction,
    t: &Chat,
    before: Option<&Chat>,
) -> rusqlite::Result<()> {
    let diff = before.map(|prev| ChatRowDiff::between(prev, t));
    if diff.is_none_or(|d| d.chats_table) {
        tx.prepare_cached(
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
        )?
        .execute(params![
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
        ])?;
    }
    // Kept in `app_state` rather than columns of their own, so the schema stays the same and a
    // build without these settings can still open the database.
    if diff.is_none_or(|d| d.compact_window) {
        let window = t.compact_window.map(|w| w.to_string());
        save_state(tx, &compact_window_key(&t.id), window)?;
    }
    if diff.is_none_or(|d| d.background) {
        save_state(tx, &background_key(&t.id), t.background.as_ref().map(json))?;
    }
    if diff.is_none_or(|d| d.favorite) {
        save_state(tx, &favorite_key(&t.id), t.favorite.then(|| "1".into()))?;
    }
    if diff.is_none_or(|d| d.pinned) {
        save_state(tx, &pinned_key(&t.id), t.pinned.then(|| "1".into()))?;
    }
    if diff.is_none_or(|d| d.unread) {
        save_state(tx, &unread_key(&t.id), t.unread.then(|| "1".into()))?;
    }
    if diff.is_none_or(|d| d.model_changes) {
        let changes = (!t.model_changes.is_empty()).then(|| json(&t.model_changes));
        save_state(tx, &model_changes_key(&t.id), changes)?;
    }
    Ok(())
}

/// Stores `value` under `key` in `app_state`, or forgets the key for None.
fn save_state(tx: &Transaction, key: &str, value: Option<String>) -> rusqlite::Result<()> {
    match value {
        Some(value) => write_state(tx, key, &value),
        None => forget_state(tx, key),
    }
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
    write_message(tx, chat_id, position, &MessageRow::new(m, &[]))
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
    /// The tool calls whose outputs, kept in rows of their own, are yet to be saved. Shared with
    /// the message, so writing a reply never copies its outputs.
    outputs: Vec<Arc<ToolCall>>,
}

impl MessageRow {
    /// The row of `m`, whose tool calls were `saved` when it was last written. A long reply has
    /// thousands of them, and all but the last few stay as they were.
    pub(super) fn new(m: &Message, saved: &[Weak<ToolCall>]) -> Self {
        let tools: Vec<ToolCall> = m.tools.iter().map(|tool| without_output(tool)).collect();
        let changed = |(i, tool): &(usize, &Arc<ToolCall>)| {
            saved.get(*i).is_none_or(|was| {
                was.strong_count() == 0 || !std::ptr::eq(was.as_ptr(), Arc::as_ptr(tool))
            })
        };
        Self {
            outputs: m
                .tools
                .iter()
                .enumerate()
                .filter(changed)
                .map(|(_, tool)| Arc::clone(tool))
                .collect(),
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

    /// Trims finished tool outputs in `message` that match a tool call persisted by this row,
    /// keeping only an excerpt in memory while SQLite holds the full output.
    pub(super) fn trim_persisted(&self, message: &mut Arc<Message>) {
        for persisted in &self.outputs {
            if persisted.output_cut
                || !matches!(persisted.status, StepStatus::Done | StepStatus::Error)
            {
                continue;
            }
            let Some(output) = persisted.output.as_deref() else {
                continue;
            };
            if !cuts(output) {
                continue;
            }
            let Some(idx) = message
                .tools
                .iter()
                .position(|live| Arc::ptr_eq(live, persisted))
            else {
                continue;
            };
            let held = HeldOutput::of(output, false);
            let tool = Arc::make_mut(&mut Arc::make_mut(message).tools[idx]);
            tool.output = Some(held.text);
            tool.output_cut = held.cut;
        }
    }
}

pub(super) fn write_message(
    tx: &Transaction,
    chat_id: &str,
    position: usize,
    m: &MessageRow,
) -> rusqlite::Result<()> {
    tx.prepare_cached(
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
    )?
    .execute(params![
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
    ])?;
    save_outputs(tx, m)
}

/// Saves the tool outputs of `m`, writing only those that changed.
fn save_outputs(tx: &Transaction, m: &MessageRow) -> rusqlite::Result<()> {
    let mut keep = tx.prepare_cached(
        "INSERT INTO tool_outputs (message_id, tool_id, output) VALUES (?1, ?2, ?3)
         ON CONFLICT (message_id, tool_id) DO UPDATE SET output = excluded.output
         WHERE tool_outputs.output <> excluded.output",
    )?;
    let mut forget =
        tx.prepare_cached("DELETE FROM tool_outputs WHERE message_id = ?1 AND tool_id = ?2")?;
    for tool in &m.outputs {
        match &tool.output {
            // Only part of it is held; the whole of it is in its row already.
            Some(_) if tool.output_cut => 0,
            Some(output) => keep.execute(params![m.id, tool.id, output])?,
            None => forget.execute(params![m.id, tool.id])?,
        };
    }
    Ok(())
}

/// A copy of `tool` without its output, which is saved in a row of its own. Every field is
/// named, so a field added to `ToolCall` has to be placed here too.
#[expect(
    clippy::unneeded_field_pattern,
    reason = "every field is named so that a field added to `ToolCall` has to be placed here"
)]
pub(super) fn without_output(tool: &ToolCall) -> ToolCall {
    let ToolCall {
        id,
        name,
        summary,
        status,
        subagent,
        parent,
        started_at,
        ended_at,
        output: _,
        output_cut: _,
        child_chat_id,
        lines,
        title,
        kind,
    } = tool;
    ToolCall {
        id: id.clone(),
        name: name.clone(),
        summary: summary.clone(),
        status: *status,
        subagent: subagent.clone(),
        parent: parent.clone(),
        started_at: *started_at,
        ended_at: *ended_at,
        output: None,
        output_cut: false,
        child_chat_id: child_chat_id.clone(),
        lines: *lines,
        title: title.clone(),
        kind: kind.clone(),
    }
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

fn optional_json<T: serde::de::DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    index: usize,
) -> rusqlite::Result<Option<T>> {
    Ok(row
        .get_ref(index)?
        .as_str_or_null()?
        .and_then(|text| serde_json::from_str(text).ok()))
}

/// Every chat, each holding only the messages `light_keeps` picks, without tool outputs, and
/// those no longer live `slim`.
pub(super) fn load_chats(conn: &Connection) -> rusqlite::Result<Vec<Chat>> {
    let mut chats = chat_rows(conn, None)?;
    if chats.is_empty() {
        return Ok(chats);
    }
    let keep = light_ids(conn)?;
    load_kept_messages(conn, &mut chats, &keep)?;
    Ok(chats)
}

/// The chat `id` with all its messages and their tool outputs, or None when it is gone.
pub(super) fn load_chat(conn: &Connection, id: &str) -> rusqlite::Result<Option<Chat>> {
    let Some(mut chat) = chat_rows(conn, Some(id))?.pop() else {
        return Ok(None);
    };
    chat.messages = load_whole(conn, id)?;
    Ok(Some(chat))
}

/// All the messages of the chat `id`, with their tool outputs.
pub(super) fn load_whole(conn: &Connection, id: &str) -> rusqlite::Result<Vec<Arc<Message>>> {
    let mut lists = vec![Vec::new()];
    let mut outputs = Outputs::new();
    load_messages(conn, &[id.to_owned()], &mut lists, None, Some(&mut outputs))?;
    let mut messages = lists.pop().unwrap_or_default();
    read_outputs(conn, id, &at_work(&messages), &mut outputs)?;
    fill_outputs(&mut messages, outputs);
    Ok(messages)
}

/// Whether `m` was sent by the user, and whether it is still at work or waiting on the user: a
/// reply streaming, a message queued, a background task, an approval asked for, a call or a
/// check still running.
pub(super) fn light_facts(m: &Message) -> (bool, bool) {
    let sent = m.role == crate::core::chats::Role::User && !m.queued;
    let live = m.is_streaming()
        || m.queued
        || m.background.iter().any(|task| task.status.is_live())
        || m.approvals
            .iter()
            .any(|a| a.status == ApprovalStatus::Pending)
        || m.tools.iter().any(|t| t.status == StepStatus::Running)
        || m.checks
            .as_ref()
            .is_some_and(|c| c.status == CheckStatus::Running);
    (sent, live)
}

/// Which of a chat's messages it keeps while not in use, from each one's `light_facts`: its last
/// turn with the message before that, and every message still live. That is all the chat list,
/// recovery and resuming read of a chat; opening it reads the rest. A kept message no longer
/// live is kept `slim`.
pub(super) fn light_keeps(facts: &[(bool, bool)]) -> impl Iterator<Item = bool> + '_ {
    let start = facts
        .iter()
        .rposition(|(sent, _)| *sent)
        .unwrap_or(facts.len().saturating_sub(1))
        .saturating_sub(1);
    facts
        .iter()
        .enumerate()
        .map(move |(i, (_, live))| i >= start || *live)
}

/// Leaves `m` as a chat not in use keeps a message no longer live: without its tool calls and
/// reasoning, which only the opened chat's transcript draws, and which can run to thousands of
/// calls in one long reply. Its words, plan, approvals and compactions stay.
pub(super) fn slim(m: &mut Message) {
    m.tools = Vec::new();
    m.parts
        .retain(|part| !matches!(part, Part::Tool { .. } | Part::Thinking { .. }));
    m.parts.shrink_to_fit();
}

/// Whether `slim` would take anything from `m`.
pub(super) fn slims(m: &Message) -> bool {
    !m.tools.is_empty()
        || m.parts
            .iter()
            .any(|part| matches!(part, Part::Tool { .. } | Part::Thinking { .. }))
}

/// The ids of the messages each chat keeps while not in use, in `(chat_id, position)` order,
/// each with whether it is live, read without their contents. `live_messages`, which the
/// database keeps as messages are written, may take a message that is not live for live, never
/// miss one that is.
fn light_ids(conn: &Connection) -> rusqlite::Result<Vec<(String, bool)>> {
    let mut stmt = conn.prepare(
        "SELECT m.chat_id, m.id,
                CASE WHEN l.id IS NULL THEN (m.role = 'user') ELSE (m.role = 'user' AND NOT m.queued) END,
                l.id IS NOT NULL
         FROM messages m
         LEFT JOIN live_messages l ON l.id = m.id
         ORDER BY m.chat_id, m.position",
    )?;
    let rows: Vec<(String, String, (bool, bool))> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, (r.get(2)?, r.get(3)?))))?
        .collect::<rusqlite::Result<_>>()?;
    let mut keep = Vec::new();
    for chat in rows.chunk_by(|a, b| a.0 == b.0) {
        let facts: Vec<(bool, bool)> = chat.iter().map(|(_, _, facts)| *facts).collect();
        keep.extend(
            chat.iter()
                .zip(light_keeps(&facts))
                .filter(|(_, kept)| *kept)
                .map(|((_, id, (_, live)), _)| (id.clone(), *live)),
        );
    }
    Ok(keep)
}

/// The chat rows, or only that of `id`, with their settings from `app_state` and no messages.
fn chat_rows(conn: &Connection, id: Option<&str>) -> rusqlite::Result<Vec<Chat>> {
    // An optional predicate with OR makes SQLite scan even for a single id.
    let filter = if id.is_some() { "WHERE id = ?1" } else { "" };
    let mut stmt = conn.prepare(&format!(
        "SELECT id, project_id, title, agent, model, session_id, created_at, access_mode, goal,
                position, folder_id, effort, archived_at, parent, slash_commands, imported_from,
                context_pending, role, role_pending
         FROM chats {filter} ORDER BY position",
    ))?;
    let mut chats: Vec<Chat> = stmt
        .query_map(rusqlite::params_from_iter(id), |r| {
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
                goal: optional_json(r, 8)?,
                position: r.get(9)?,
                folder_id: r.get(10)?,
                effort: r.get(11)?,
                compact_window: None,
                background: None,
                archived_at: r.get(12)?,
                parent: optional_json(r, 13)?,
                slash_commands: from_json(r, 14)?,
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
    Ok(chats)
}

/// The `app_state` table, but for what `chat_rows` reads into the chats.
pub(super) fn load_state(conn: &Connection) -> rusqlite::Result<BTreeMap<String, String>> {
    conn.prepare(
        "SELECT key, value FROM app_state
         WHERE NOT (key LIKE 'compact-window:%' OR key LIKE 'chat-background:%'
            OR key LIKE 'favorite:%' OR key LIKE 'pinned:%' OR key LIKE 'unread:%'
            OR key LIKE 'model-changes:%')",
    )?
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
    .collect()
}

type Contents = (Vec<Arc<ToolCall>>, Parts);

/// The calls and parts of a message, without the calls and reasoning when it is kept `slim`.
/// When `outputs` is given, any output still kept inside a call (a message not saved since
/// `tool_outputs` got rows of its own) is cut down as it is read and collected into it.
fn decode(
    tools: &str,
    parts: &str,
    slim: bool,
    message_id: &str,
    outputs: Option<&mut Outputs>,
) -> Contents {
    let mut parts = Parts::from(decode_list::<Arc<Part>>(parts));
    if slim {
        parts.retain(|part| !matches!(part, Part::Tool { .. } | Part::Thinking { .. }));
        parts.shrink_to_fit();
        return (Vec::new(), parts);
    }
    // Read straight into their `Arc`s: mapping a decoded `Vec<ToolCall>` into them would collect
    // in place, leaving each message's list holding the whole calls' buffer behind its pointers.
    let mut calls: Vec<Arc<ToolCall>> = decode_list(tools);
    let mut inline = HashMap::new();
    for call in &mut calls {
        // Outputs are loaded separately when a chat opens. A call just decoded is not shared.
        if let Some(call) = Arc::get_mut(call)
            && let Some(output) = call.output.take()
            && outputs.is_some()
        {
            let whole = matches!(call.status, StepStatus::Running | StepStatus::Pending);
            inline.insert(call.id.clone(), HeldOutput::of(&output, whole));
        }
    }
    if !inline.is_empty()
        && let Some(outputs) = outputs
    {
        outputs.insert(message_id.to_owned(), inline);
    }
    (calls, parts)
}

/// Loads one bounded page of messages for `chat_id` directly from SQLite using the
/// `(chat_id, position)` index, returning `(messages_oldest_first, has_more)`.
///
/// Only the tool outputs belonging to messages in the returned page are read, avoiding full-chat
/// hydration for cold chats.
pub(super) fn load_message_page(
    conn: &Connection,
    chat_id: &str,
    before_id: Option<&str>,
    limit: usize,
) -> rusqlite::Result<(Vec<Arc<Message>>, bool)> {
    let limit = limit.max(1);
    let fetch = i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX);
    let before_pos = match before_id {
        Some(id) => {
            let pos: Option<i64> = conn
                .query_row(
                    "SELECT position FROM messages WHERE chat_id = ?1 AND id = ?2",
                    params![chat_id, id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(pos) = pos else {
                return Ok((Vec::new(), false));
            };
            Some(pos)
        }
        None => None,
    };

    let mut outputs = Outputs::new();
    let mut messages = Vec::with_capacity(limit.saturating_add(1));
    if let Some(pos) = before_pos {
        let mut stmt = conn.prepare(
            "SELECT chat_id, id, role, text, created_at, status, tools, plan, files, error,
                    approvals, attachments, steer, finished_at, usage, queued, parts, cut_off,
                    refusal, turn, checks, cursor, review, via, background
             FROM messages
             WHERE chat_id = ?1 AND position < ?2
             ORDER BY position DESC
             LIMIT ?3",
        )?;
        let mut rows = stmt.query(params![chat_id, pos, fetch])?;
        while let Some(r) = rows.next()? {
            messages.push(Arc::new(decode_message_row(r, false, Some(&mut outputs))?));
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT chat_id, id, role, text, created_at, status, tools, plan, files, error,
                    approvals, attachments, steer, finished_at, usage, queued, parts, cut_off,
                    refusal, turn, checks, cursor, review, via, background
             FROM messages
             WHERE chat_id = ?1
             ORDER BY position DESC
             LIMIT ?2",
        )?;
        let mut rows = stmt.query(params![chat_id, fetch])?;
        while let Some(r) = rows.next()? {
            messages.push(Arc::new(decode_message_row(r, false, Some(&mut outputs))?));
        }
    }

    let has_more = messages.len() > limit;
    if has_more {
        messages.truncate(limit);
    }
    messages.reverse();

    if !messages.is_empty() {
        let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
        let whole = at_work(&messages);
        read_outputs_for_messages(conn, &ids, &whole, &mut outputs)?;
        fill_outputs(&mut messages, outputs);
    }
    Ok((messages, has_more))
}

/// Reads saved tool outputs only for the listed `message_ids`.
fn read_outputs_for_messages(
    conn: &Connection,
    message_ids: &[&str],
    whole: &HashSet<(&str, &str)>,
    outputs: &mut Outputs,
) -> rusqlite::Result<()> {
    if message_ids.is_empty() {
        return Ok(());
    }
    let ids_json = json(&message_ids);
    let mut stmt = conn.prepare(
        "SELECT o.message_id, o.tool_id, o.output
         FROM json_each(?1) AS ids
         JOIN tool_outputs AS o ON o.message_id = ids.value",
    )?;
    let mut rows = stmt.query([&ids_json])?;
    while let Some(row) = rows.next()? {
        let (message, tool): (String, String) = (row.get(0)?, row.get(1)?);
        let output = HeldOutput::of(
            row.get_ref(2)?.as_str()?,
            whole.contains(&(message.as_str(), tool.as_str())),
        );
        outputs.entry(message).or_default().insert(tool, output);
    }
    Ok(())
}

/// Reads the messages of the chats `ids` into `lists`, in the same order, or only those in
/// `keep`. A single chat is read by its id; more are read in one pass over every message.
///
/// Every message is decoded on the calling thread. Calls decoded on short-lived threads outlive
/// them, which leaves the memory those threads took scattered in pages nothing else reuses.
fn load_messages(
    conn: &Connection,
    ids: &[String],
    lists: &mut [Vec<Arc<Message>>],
    keep: Option<&HashMap<String, bool>>,
    mut outputs: Option<&mut Outputs>,
) -> rusqlite::Result<()> {
    let only = match ids {
        [id] => Some(id.as_str()),
        _ => None,
    };
    let filter = if only.is_some() {
        "WHERE chat_id = ?1"
    } else {
        ""
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT chat_id, id, role, text, created_at, status, tools, plan, files, error, approvals,
                attachments, steer, finished_at, usage, queued, parts, cut_off, refusal, turn,
                checks, cursor, review, via, background
         FROM messages {filter} ORDER BY chat_id, position",
    ))?;
    let mut by_chat: HashMap<_, _> = ids
        .iter()
        .map(String::as_str)
        .zip(lists.iter_mut())
        .collect();
    let mut rows = stmt.query(rusqlite::params_from_iter(only))?;
    while let Some(r) = rows.next()? {
        let Some(messages) = by_chat.get_mut(r.get_ref(0)?.as_str()?) else {
            continue;
        };
        // A message left out of `keep` is not read; one kept but not live is read slim.
        let slim = match keep {
            None => false,
            Some(keep) => match keep.get(r.get_ref(1)?.as_str()?) {
                None => continue,
                Some(live) => !live,
            },
        };
        let message = decode_message_row(r, slim, outputs.as_deref_mut())?;
        messages.push(Arc::new(message));
    }
    Ok(())
}

/// Reads only the kept messages `keep` (already ordered by `(chat_id, position)` from
/// `light_ids`) by primary key into `chats`. Non-live rows are kept `slim` and skip
/// materializing `tools` in SQLite.
///
/// Every message is decoded on the calling thread, for the same allocator locality reason as
/// `load_messages`.
fn load_kept_messages(
    conn: &Connection,
    chats: &mut [Chat],
    keep: &[(String, bool)],
) -> rusqlite::Result<()> {
    if chats.is_empty() || keep.is_empty() {
        return Ok(());
    }
    let keep_json = json(&keep);
    let mut stmt = conn.prepare(
        "SELECT m.chat_id, m.id, m.role, m.text, m.created_at, m.status,
                CASE WHEN json_extract(k.value, '$[1]') THEN m.tools ELSE '[]' END,
                m.plan, m.files, m.error, m.approvals, m.attachments, m.steer,
                m.finished_at, m.usage, m.queued, m.parts, m.cut_off, m.refusal,
                m.turn, m.checks, m.cursor, m.review, m.via, m.background, k.key
         FROM json_each(?1) AS k
         CROSS JOIN messages m ON m.id = json_extract(k.value, '$[0]')",
    )?;
    let mut by_chat: HashMap<&str, &mut Vec<Arc<Message>>> = chats
        .iter_mut()
        .map(|chat| (chat.id.as_str(), &mut chat.messages))
        .collect();
    let mut rows = stmt.query([keep_json])?;
    while let Some(r) = rows.next()? {
        let Some(messages) = by_chat.get_mut(r.get_ref(0)?.as_str()?) else {
            continue;
        };
        let idx: usize = r.get(25)?;
        let slim = !keep.get(idx).is_some_and(|(_, live)| *live);
        messages.push(Arc::new(decode_message_row(r, slim, None)?));
    }
    Ok(())
}

/// Decodes a message row whose columns match the 25-column projection used by `load_messages`
/// and `load_kept_messages`.
fn decode_message_row(
    r: &rusqlite::Row<'_>,
    slim: bool,
    outputs: Option<&mut Outputs>,
) -> rusqlite::Result<Message> {
    let mut message = Message {
        id: r.get(1)?,
        role: dec(r.get(2)?)?,
        text: r.get(3)?,
        created_at: r.get(4)?,
        status: dec(r.get(5)?)?,
        tools: Vec::new(),
        plan: from_json(r, 7)?,
        files: from_json(r, 8)?,
        error: r.get(9)?,
        approvals: from_json(r, 10)?,
        attachments: from_json(r, 11)?,
        steer: r.get(12)?,
        queued: r.get(15)?,
        // A task still live here was cut off by the app closing; recovery marks it
        // stopped.
        background: optional_json(r, 24)?.unwrap_or_default(),
        finished_at: r.get(13)?,
        usage: optional_json(r, 14)?,
        cut_off: r.get(17)?,
        refusal: optional_json(r, 18)?,
        parts: Parts::new(),
        turn: optional_json(r, 19)?,
        checks: optional_json(r, 20)?,
        cursor: r.get(21)?,
        review: optional_json(r, 22)?,
        via: optional_json(r, 23)?,
    };
    let tools = if slim { "[]" } else { r.get_ref(6)?.as_str()? };
    (message.tools, message.parts) =
        decode(tools, r.get_ref(16)?.as_str()?, slim, &message.id, outputs);
    Ok(message)
}

/// A saved tool output as a read chat holds it, and whether that is only an excerpt.
struct HeldOutput {
    text: String,
    cut: bool,
}

impl HeldOutput {
    /// Holds `output` whole, or only its excerpt when it `cuts` and `whole` is false.
    fn of(output: &str, whole: bool) -> Self {
        let cut = !whole && cuts(output);
        let text = if cut {
            excerpt(output)
        } else {
            output.to_owned()
        };
        Self { text, cut }
    }
}

/// Adds the saved tool outputs of the chat `chat_id` from `tool_outputs` into `outputs`,
/// overwriting any legacy outputs collected from `messages.tools`. Each output is cut down as
/// its row is read, so the chat's whole outputs are never all in memory at once. The calls
/// `whole` names (by message and call) are still at work and keep theirs whole.
fn read_outputs(
    conn: &Connection,
    chat_id: &str,
    whole: &HashSet<(&str, &str)>,
    outputs: &mut Outputs,
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(
        "SELECT o.message_id, o.tool_id, o.output FROM tool_outputs o
         JOIN messages m ON m.id = o.message_id WHERE m.chat_id = ?1",
    )?;
    let mut rows = stmt.query([chat_id])?;
    while let Some(row) = rows.next()? {
        let (message, tool): (String, String) = (row.get(0)?, row.get(1)?);
        // Borrowed from the row, so a long output is copied only as far as it is held.
        let output = HeldOutput::of(
            row.get_ref(2)?.as_str()?,
            whole.contains(&(message.as_str(), tool.as_str())),
        );
        outputs.entry(message).or_default().insert(tool, output);
    }
    Ok(())
}

/// The calls in `messages` still at work, by message and call: their outputs are read whole.
fn at_work(messages: &[Arc<Message>]) -> HashSet<(&str, &str)> {
    messages
        .iter()
        .flat_map(|m| m.tools.iter().map(move |t| (m.id.as_str(), t)))
        .filter(|(_, t)| matches!(t.status, StepStatus::Running | StepStatus::Pending))
        .map(|(m, t)| (m, t.id.as_str()))
        .collect()
}

/// Gives the calls in `messages` still without an output theirs from `saved`.
fn fill_outputs(messages: &mut [Arc<Message>], mut saved: Outputs) {
    for message in messages {
        let Some(outputs) = saved.get_mut(&message.id) else {
            continue;
        };
        if !message.tools.iter().any(|t| t.output.is_none()) {
            continue;
        }
        for tool in &mut Arc::make_mut(message).tools {
            if tool.output.is_none()
                && let Some(output) = outputs.remove(&tool.id)
            {
                let tool = Arc::make_mut(tool);
                // A chat saved before a message's words were kept reads them from its card.
                if tool.title.is_none() {
                    tool.title =
                        patchwork_domain::chats::said_by(&tool.name, &tool.summary, &output.text);
                }
                tool.output_cut = output.cut;
                tool.output = Some(output.text);
            }
        }
    }
}

/// The longest output a chat read from the database holds whole. A transcript shows a call's
/// output only once its row is opened, which reads it whole again; shut, the row reads no more
/// than the first and last lines of it (an exit code, a server's address, the tests' tally).
/// It is the excerpt's length, so an output is cut only when that holds less.
const OUTPUT_HELD: usize = OUTPUT_HEAD + OUTPUT_TAIL;

/// How much of the start and of the end of a longer output a read chat holds.
/// The head keeps a command's first lines, such as a dev server's address; the tail keeps its
/// last, such as the tests' tally.
const OUTPUT_HEAD: usize = 256;
const OUTPUT_TAIL: usize = 1 << 10;

/// Whether a read chat holds only the start and end of `output`: one longer than
/// `OUTPUT_HELD` that is not drawn as a card, which needs all of it.
fn cuts(output: &str) -> bool {
    output.len() > OUTPUT_HELD && ToolCard::parse(output).is_none() && app_view(output).is_none()
}

/// The first `OUTPUT_HEAD` and the last `OUTPUT_TAIL` bytes of `output`, at character
/// boundaries, with a line marking what is left out between them.
fn excerpt(output: &str) -> String {
    /// What stands for the part left out.
    const GAP: &str = "\n…\n";
    let mut head = OUTPUT_HEAD.min(output.len());
    while !output.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = output.len().saturating_sub(OUTPUT_TAIL).max(head);
    while !output.is_char_boundary(tail) {
        tail += 1;
    }
    let (head, tail) = (&output[..head], &output[tail..]);
    let mut cut = String::with_capacity(head.len() + GAP.len() + tail.len());
    cut.push_str(head);
    cut.push_str(GAP);
    cut.push_str(tail);
    cut
}

/// The whole output the call `tool_id` of the message `message_id` returned, as saved.
pub(super) fn read_output(
    conn: &Connection,
    message_id: &str,
    tool_id: &str,
) -> rusqlite::Result<Option<String>> {
    let saved = conn
        .query_row(
            "SELECT output FROM tool_outputs WHERE message_id = ?1 AND tool_id = ?2",
            [message_id, tool_id],
            |r| r.get(0),
        )
        .optional()?;
    if saved.is_some() {
        return Ok(saved);
    }
    // A message not saved since outputs got rows of their own still has them in its calls.
    let tools: Option<String> = conn
        .query_row(
            "SELECT tools FROM messages WHERE id = ?1",
            [message_id],
            |r| r.get(0),
        )
        .optional()?;
    let tools: Vec<ToolCall> = tools.map(|t| decode_list(&t)).unwrap_or_default();
    Ok(tools
        .into_iter()
        .find(|tool| tool.id == tool_id)
        .and_then(|tool| tool.output))
}

/// Copies the saved tool outputs of each message `from` to the message `to`, keeping any
/// `to` has already: a copied message holds only part of a long output.
pub(super) fn copy_outputs(tx: &Transaction, pairs: &[(String, String)]) -> rusqlite::Result<()> {
    let mut copy = tx.prepare(
        "INSERT OR IGNORE INTO tool_outputs (message_id, tool_id, output)
         SELECT ?2, tool_id, output FROM tool_outputs WHERE message_id = ?1",
    )?;
    for (from, to) in pairs {
        copy.execute([from, to])?;
    }
    Ok(())
}
