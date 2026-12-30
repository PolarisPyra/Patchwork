use std::collections::HashMap;
use std::sync::Arc;
use super::super::chats::read_output;
use crate::core::chats::{Chat, Message, Role, TokenUsage};
use super::{Held, Store};

/// Replies with their token counts, by chat id, as `(message id, when, usage)`.
type Usages = HashMap<String, Vec<(String, u64, TokenUsage)>>;

impl Store {
    /// A copy of every chat. A chat not in use is light: it holds its last turn and its live
    /// messages, without tool outputs.
    pub fn chats(&self) -> Vec<Chat> {
        self.lock().chats.iter().map(|t| t.chat.clone()).collect()
    }

    /// Every chat's entry in the chat list. `make` builds one the first time it is asked
    /// for, and it is kept until its chat changes.
    pub(crate) fn summaries(&self, make: impl Fn(&Chat) -> Chat) -> Vec<Arc<Chat>> {
        self.lock()
            .chats
            .iter()
            .map(|t| Arc::clone(t.summary.get_or_init(|| Arc::new(make(&t.chat)))))
            .collect()
    }

    /// Runs `f` over the chats without copying them. A chat not in use is light, as in
    /// [`Self::chats`].
    pub fn with_chats<R>(&self, f: impl FnOnce(&[Held]) -> R) -> R {
        f(&self.lock().chats)
    }

    /// Searches `chat_ids` newest-first for the latest message containing all `words` without
    /// filling the recent-chat cache with tool outputs.
    ///
    /// Whole chats can have unsaved messages and are scanned from an in-memory snapshot; light
    /// chats are queried in 128-chat SQLite batches. Returns `None` if `stopped()` becomes true.
    pub(crate) fn find_messages_text<S: AsRef<str>>(
        &self,
        chat_ids: &[S],
        words: &[String],
        matches: impl Fn(&str) -> bool,
        stopped: impl Fn() -> bool,
    ) -> Option<HashMap<String, String>> {
        const CHUNK_SIZE: usize = 128;
        const MAX_SQL_WORDS: usize = 32;

        if chat_ids.is_empty() {
            return Some(HashMap::new());
        }
        let mut whole_chats = Vec::new();
        let mut light_ids = Vec::new();
        {
            let inner = self.lock();
            for chat_id in chat_ids {
                let id = chat_id.as_ref();
                let Some(idx) = inner.index(id) else {
                    continue;
                };
                let held = &inner.chats[idx];
                if held.whole {
                    whole_chats.push((held.id.clone(), held.messages.clone()));
                } else {
                    light_ids.push(held.id.clone());
                }
            }
        }
        let mut found = HashMap::new();
        for (id, messages) in whole_chats {
            if stopped() {
                return None;
            }
            if let Some(text) = messages
                .iter()
                .rev()
                .find(|m| matches(&m.text))
                .map(|m| m.text.clone())
            {
                found.insert(id, text);
            }
        }
        let ascii_sql = words.len() <= MAX_SQL_WORDS && words.iter().all(|w| w.is_ascii());
        for chunk in light_ids.chunks(CHUNK_SIZE) {
            if stopped() {
                return None;
            }
            let batch = if ascii_sql {
                self.find_saved_texts_ascii(chunk, words)
            } else {
                self.find_saved_texts_unicode(chunk, &matches)
            };
            match batch {
                Ok(hits) => found.extend(hits),
                Err(_) => {
                    // Fall back to the usual chat read, which can still supply held messages.
                    for id in chunk {
                        if stopped() {
                            return None;
                        }
                        if let Some(text) = self.chat(id).and_then(|chat| {
                            chat.messages
                                .iter()
                                .rev()
                                .find(|m| matches(&m.text))
                                .map(|m| m.text.clone())
                        }) {
                            found.insert(id.clone(), text);
                        }
                    }
                }
            }
        }
        Some(found)
    }

    fn find_saved_texts_ascii(
        &self,
        chat_ids: &[String],
        words: &[String],
    ) -> rusqlite::Result<Vec<(String, String)>> {
        let ids_json = super::json(&chat_ids);
        let mut sql = String::from(
            "SELECT m.chat_id, m.text, MAX(m.position)
             FROM json_each(?1) AS ids
             JOIN messages AS m ON m.chat_id = ids.value",
        );
        if !words.is_empty() {
            use std::fmt::Write as _;

            sql.push_str(" WHERE ");
            for (idx, _) in words.iter().enumerate() {
                if idx > 0 {
                    sql.push_str(" AND ");
                }
                let param = idx + 2;
                let _ = write!(sql, "instr(lower(m.text), ?{param}) > 0");
            }
        }
        sql.push_str(" GROUP BY m.chat_id");
        let conn = self.database.reader()?;
        let mut stmt = conn.prepare(&sql)?;
        let params = std::iter::once(ids_json.as_str()).chain(words.iter().map(String::as_str));
        let rows = stmt
            .query_map(rusqlite::params_from_iter(params), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    fn find_saved_texts_unicode(
        &self,
        chat_ids: &[String],
        matches: impl Fn(&str) -> bool,
    ) -> rusqlite::Result<Vec<(String, String)>> {
        let ids_json = super::json(&chat_ids);
        let conn = self.database.reader()?;
        let mut stmt = conn.prepare(
            "SELECT m.chat_id, m.text
             FROM json_each(?1) AS ids
             JOIN messages AS m ON m.chat_id = ids.value
             ORDER BY m.chat_id, m.position DESC",
        )?;
        let mut rows = stmt.query([&ids_json])?;
        let mut hits = Vec::new();
        let mut matched_chat: Option<String> = None;
        while let Some(row) = rows.next()? {
            let chat_id = row.get_ref(0)?.as_str()?;
            if matched_chat.as_deref() == Some(chat_id) {
                continue;
            }
            let text = row.get_ref(1)?.as_str()?;
            if matches(text) {
                matched_chat = Some(chat_id.to_owned());
                hits.push((chat_id.to_owned(), text.to_owned()));
            }
        }
        Ok(hits)
    }

    /// The id of the newest assistant message in chat `id`: read in memory for whole chats, or
    /// via a 1-row index lookup for light chats without hydrating messages or tool outputs.
    pub(crate) fn last_assistant_message_id(&self, id: &str) -> Option<String> {
        {
            let inner = self.lock();
            let held = &inner.chats[inner.index(id)?];
            if held.whole {
                return held
                    .messages
                    .iter()
                    .rfind(|m| m.role == Role::Assistant)
                    .map(|m| m.id.clone());
            }
        }
        let saved = self.database.reader().and_then(|conn| {
            use rusqlite::OptionalExtension as _;

            conn.prepare_cached(
                "SELECT id FROM messages WHERE chat_id = ?1 AND role = 'assistant'
                 ORDER BY position DESC LIMIT 1",
            )?
            .query_row([id], |row| row.get::<_, String>(0))
            .optional()
        });
        match saved {
            Ok(found) => found,
            Err(_) => self
                .with_chat(id, |t| {
                    t.messages
                        .iter()
                        .rfind(|m| m.role == Role::Assistant)
                        .map(|m| m.id.clone())
                })
                .flatten(),
        }
    }

    /// A copy of the chat `id`, whole.
    pub fn chat(&self, id: &str) -> Option<Chat> {
        self.with_chat(id, Chat::clone)
    }

    /// Returns a bounded chronological page of messages for `id`, plus whether older messages
    /// remain (`has_more`).
    ///
    /// Whole chats (including any chat with live streaming or unsaved messages) slice directly
    /// from memory. Light chats query SQLite at the storage boundary without hydrating the full
    /// conversation into memory.
    pub fn message_page(
        &self,
        id: &str,
        before_id: Option<&str>,
        limit: usize,
    ) -> Option<(Vec<Arc<Message>>, bool)> {
        let limit = limit.max(1);
        let in_memory = {
            let inner = self.lock();
            let index = inner.index(id)?;
            let held = &inner.chats[index];
            held.whole.then(|| {
                let messages = &held.chat.messages;
                let end = match before_id {
                    Some(cursor) => messages.iter().position(|m| m.id == cursor)?,
                    None => messages.len(),
                };
                let start = end.saturating_sub(limit);
                Some((messages[start..end].to_vec(), start > 0))
            })
        };
        if let Some(sliced) = in_memory {
            return Some(sliced.unwrap_or_else(|| (Vec::new(), false)));
        }
        match self
            .database
            .reader()
            .and_then(|conn| super::super::chats::load_message_page(&conn, id, before_id, limit))
        {
            Ok(page) => Some(page),
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read message page of {{chat}}: {{error}}");
                let inner = self.lock();
                let index = inner.index(id)?;
                let messages = &inner.chats[index].chat.messages;
                let end = match before_id {
                    Some(cursor) => messages.iter().position(|m| m.id == cursor).unwrap_or(0),
                    None => messages.len(),
                };
                let start = end.saturating_sub(limit);
                Some((messages[start..end].to_vec(), start > 0))
            }
        }
    }

    /// Runs `f` over the chat `id`, whole, without copying it. The store is
    /// held while `f` runs, so `f` takes what it needs and leaves the work for after.
    pub fn with_chat<R>(&self, id: &str, f: impl FnOnce(&Chat) -> R) -> Option<R> {
        let (inner, index) = match self.whole(id, None)? {
            Ok(whole) => whole,
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the messages of {{chat}}: {{error}}");
                let inner = self.lock();
                let index = inner.index(id)?;
                (inner, index)
            }
        };
        Some(f(&inner.chats[index].chat))
    }

    /// Runs `f` over the chat `id` as it is held, for what a light chat has too: everything but
    /// its older messages and its tool outputs.
    ///
    /// Never reads the database, so it is quick enough for the UI thread.
    pub fn with_chat_as_held<R>(&self, id: &str, f: impl FnOnce(&Chat) -> R) -> Option<R> {
        let inner = self.lock();
        inner.chats.iter().find(|t| t.id == id).map(|t| f(&t.chat))
    }

    /// Whether the chat `id` is there. Never reads the database.
    pub fn has_chat(&self, id: &str) -> bool {
        self.lock().chats.iter().any(|t| t.id == id)
    }

    /// A copy of the chat `id` as it is held, and whether it is whole.
    ///
    /// Never reads the database, so it is quick enough for the UI thread; a chat not in use
    /// comes light until [`Self::read_outputs`] has run.
    pub fn chat_as_held(&self, id: &str) -> Option<(Chat, bool)> {
        let mut inner = self.lock();
        let index = inner.index(id)?;
        if inner.chats[index].whole {
            inner.touch(index);
        }
        let held = &inner.chats[index];
        Some((held.chat.clone(), held.whole))
    }

    /// Makes the chat `id` whole, reading its messages and their tool outputs from the
    /// database, and returns a copy of it; None when it is gone or cannot be read.
    ///
    /// The copy keeps the messages loaded until the pane that asked takes its own snapshot.
    pub fn read_outputs(&self, id: &str) -> Option<Chat> {
        match self.whole(id, None)? {
            Ok((inner, index)) => Some(inner.chats[index].chat.clone()),
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the messages of {{chat}}: {{error}}");
                None
            }
        }
    }

    /// The whole output the call `tool_id` of the message `message_id` returned, which a chat
    /// in memory may hold only part of (`ToolCall::output_cut`); None when it saved none.
    pub fn tool_output(&self, message_id: &str, tool_id: &str) -> Option<String> {
        self.database
            .reader()
            .and_then(|conn| read_output(&conn, message_id, tool_id))
            .unwrap_or_else(|e| {
                log::warn!(error:% = e; "could not read a tool's output: {{error}}");
                None
            })
    }

    /// Each chat's replies with token counts: from memory for a whole chat, and from the database
    /// for a light one, which holds few of them.
    pub(crate) fn usage_by_chat(&self) -> Usages {
        // A whole chat may hold replies not yet written.
        let held: Usages = self
            .lock()
            .chats
            .iter()
            .filter(|held| held.whole)
            .map(|held| {
                let replies = held
                    .messages
                    .iter()
                    .filter_map(|m| {
                        Some((
                            m.id.clone(),
                            m.finished_at.unwrap_or(m.created_at),
                            m.usage?,
                        ))
                    })
                    .collect();
                (held.id.clone(), replies)
            })
            .collect();
        // Read after what is in memory, so a chat made light in between is found here whole.
        let stored = self.database.reader().and_then(|conn| {
            conn.prepare(
                "SELECT chat_id, id, coalesce(finished_at, created_at), usage FROM messages
                 WHERE usage IS NOT NULL ORDER BY chat_id, position",
            )?
            .query_map([], |r| {
                let usage: Option<TokenUsage> = serde_json::from_str(r.get_ref(3)?.as_str()?).ok();
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u64>(2)?,
                    usage,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        });
        let mut by_chat = Usages::new();
        match stored {
            Ok(rows) => {
                for (chat, id, at, usage) in rows {
                    if let Some(usage) = usage {
                        by_chat.entry(chat).or_default().push((id, at, usage));
                    }
                }
            }
            Err(e) => {
                log::warn!(error:% = e; "could not read the token counts of replies: {{error}}");
            }
        }
        by_chat.extend(held);
        by_chat
    }

    /// `(agent, session_id)` of every chat that has a session, for de-duplicating imports.
    pub fn session_keys(&self) -> Vec<(crate::core::provider::AgentKind, String)> {
        self.lock()
            .chats
            .iter()
            .filter_map(|t| Some((t.agent, t.session_id.clone()?)))
            .collect()
    }

    /// OpenCode sessions already imported as chats.
    pub fn imported_sources(&self) -> Vec<String> {
        self.lock()
            .chats
            .iter()
            .filter_map(|t| t.imported_from.clone())
            .collect()
    }

    /// Replies with token counts of the chat `chat_id` from its `from`th message on: from memory
    /// when the chat is whole (so unwritten streaming usage is never missed), and from the
    /// database without hydrating messages or tool outputs when it is light.
    pub(crate) fn chat_usage(&self, chat_id: &str, from: usize) -> Vec<(String, u64, TokenUsage)> {
        {
            let inner = self.lock();
            let Some(held) = inner.chats.iter().find(|t| t.id == chat_id) else {
                return Vec::new();
            };
            if held.whole {
                return held
                    .messages
                    .iter()
                    .skip(from)
                    .filter_map(|m| {
                        Some((
                            m.id.clone(),
                            m.finished_at.unwrap_or(m.created_at),
                            m.usage?,
                        ))
                    })
                    .collect();
            }
        }
        let stored = self.database.reader().and_then(|conn| {
            if from == 0 {
                conn.prepare(
                    "SELECT id, coalesce(finished_at, created_at), usage FROM messages
                     WHERE chat_id = ?1 AND usage IS NOT NULL ORDER BY position",
                )?
                .query_map([chat_id], |r| {
                    let usage: Option<TokenUsage> =
                        serde_json::from_str(r.get_ref(2)?.as_str()?).ok();
                    Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?, usage))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            } else {
                let offset = i64::try_from(from).unwrap_or(i64::MAX);
                conn.prepare(
                    "SELECT id, coalesce(finished_at, created_at), usage FROM (
                         SELECT id, finished_at, created_at, usage, position FROM messages
                         WHERE chat_id = ?1 ORDER BY position LIMIT -1 OFFSET ?2
                     ) WHERE usage IS NOT NULL ORDER BY position",
                )?
                .query_map(rusqlite::params![chat_id, offset], |r| {
                    let usage: Option<TokenUsage> =
                        serde_json::from_str(r.get_ref(2)?.as_str()?).ok();
                    Ok((r.get::<_, String>(0)?, r.get::<_, u64>(1)?, usage))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            }
        });
        match stored {
            Ok(rows) => rows
                .into_iter()
                .filter_map(|(id, at, usage)| Some((id, at, usage?)))
                .collect(),
            Err(e) => {
                log::warn!(chat:% = chat_id, error:% = e; "could not read the token counts of {{chat}}: {{error}}");
                Vec::new()
            }
        }
    }

    /// Each requested chat's replies with token counts: from memory for whole chats (so unwritten
    /// streaming usage is never missed), and from a single batched database query for light chats
    /// without hydrating messages or tool outputs.
    pub(crate) fn chats_usage<S: AsRef<str>>(&self, chat_ids: &[S]) -> Usages {
        if chat_ids.is_empty() {
            return Usages::new();
        }
        let mut by_chat = Usages::new();
        let mut light_ids: Vec<String> = Vec::new();
        {
            let inner = self.lock();
            let wanted: std::collections::HashSet<&str> =
                chat_ids.iter().map(AsRef::as_ref).collect();
            for held in &inner.chats {
                if !wanted.contains(held.id.as_str()) {
                    continue;
                }
                if held.whole {
                    let replies = held
                        .messages
                        .iter()
                        .filter_map(|m| {
                            Some((
                                m.id.clone(),
                                m.finished_at.unwrap_or(m.created_at),
                                m.usage?,
                            ))
                        })
                        .collect();
                    by_chat.insert(held.id.clone(), replies);
                } else {
                    light_ids.push(held.id.clone());
                }
            }
        }
        if light_ids.is_empty() {
            return by_chat;
        }
        let ids_json = super::json(&light_ids);
        let stored = self.database.reader().and_then(|conn| {
            conn.prepare(
                "SELECT m.chat_id, m.id, coalesce(m.finished_at, m.created_at), m.usage
                 FROM json_each(?1) AS ids
                 JOIN messages AS m ON m.chat_id = ids.value
                 WHERE m.usage IS NOT NULL
                 ORDER BY m.chat_id, m.position",
            )?
            .query_map([&ids_json], |r| {
                let usage: Option<TokenUsage> = serde_json::from_str(r.get_ref(3)?.as_str()?).ok();
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, u64>(2)?,
                    usage,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        });
        match stored {
            Ok(rows) => {
                for (chat, id, at, usage) in rows {
                    if let Some(usage) = usage {
                        by_chat.entry(chat).or_default().push((id, at, usage));
                    }
                }
            }
            Err(e) => {
                log::warn!(error:% = e; "could not read the token counts of replies: {{error}}");
            }
        }
        by_chat
    }
}
