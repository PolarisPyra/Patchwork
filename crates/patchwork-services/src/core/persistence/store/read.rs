use std::collections::HashMap;
use std::sync::Arc;
use rusqlite::{Connection, OpenFlags};
use super::super::chats::{load_whole, read_output};
use crate::core::chats::{Chat, TokenUsage};
use super::{Held, Store, stop_streaming};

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

    /// A copy of the chat `id`, whole.
    pub fn chat(&self, id: &str) -> Option<Chat> {
        self.with_chat(id, Chat::clone)
    }

    /// Runs `f` over the chat `id`, whole, without copying it. The store is
    /// held while `f` runs, so `f` takes what it needs and leaves the work for after.
    pub fn with_chat<R>(&self, id: &str, f: impl FnOnce(&Chat) -> R) -> Option<R> {
        let mut inner = self.lock();
        let index = match inner.hydrated(id)? {
            Ok(index) => index,
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the messages of {{chat}}: {{error}}");
                inner.chats.iter().position(|t| t.id == id)?
            }
        };
        Some(f(&inner.chats[index].chat))
    }

    /// A copy of the chat `id` as it is held, and whether it is whole.
    ///
    /// Never reads the database, so it is quick enough for the UI thread; a chat not in use
    /// comes light until [`Self::read_outputs`] has run.
    pub fn chat_as_held(&self, id: &str) -> Option<(Chat, bool)> {
        let inner = self.lock();
        let held = inner.chats.iter().find(|t| t.id == id)?;
        Some((held.chat.clone(), held.whole))
    }

    /// Makes the chat `id` whole, reading its messages and their tool outputs on a database
    /// connection of its own.
    ///
    /// The store stays free while the chat loads, so this is the way to open a chat from off
    /// the UI thread without the UI waiting on the store meanwhile.
    pub fn read_outputs(&self, id: &str) -> Option<Chat> {
        let (path, epoch) = {
            let mut inner = self.lock();
            let index = inner.chats.iter().position(|t| t.id == id)?;
            if inner.chats[index].whole {
                inner.touch(index);
                return Some(inner.chats[index].chat.clone());
            }
            let path = inner.conn.path().map(std::path::PathBuf::from);
            (path, inner.chats[index].epoch)
        };
        // An in-memory database has no path, and is read through the store's own connection.
        let Some(path) = path.filter(|p| !p.as_os_str().is_empty()) else {
            return self.chat(id);
        };
        let saved = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|conn| load_whole(&conn, id));
        let mut saved = match saved {
            Ok(saved) => saved,
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the messages of {{chat}}: {{error}}");
                return None;
            }
        };
        let mut inner = self.lock();
        let index = inner.chats.iter().position(|t| t.id == id)?;
        // A chat made whole meanwhile, and maybe changed and made light again, is newer than
        // what was read; it is read again through the store.
        if inner.chats[index].epoch != epoch {
            drop(inner);
            return self.chat(id);
        }
        if inner.shared {
            stop_streaming(&mut saved);
        }
        inner.chats[index].install(saved);
        inner.touch(index);
        inner.lighten_unused();
        // Pin the loaded messages until the receiving pane takes its own snapshot.
        Some(inner.chats[index].chat.clone())
    }

    /// The whole output the call `tool_id` of the message `message_id` returned, which a chat
    /// in memory may hold only part of (`ToolCall::output_cut`); None when it saved none.
    pub fn tool_output(&self, message_id: &str, tool_id: &str) -> Option<String> {
        read_output(&self.lock().conn, message_id, tool_id).unwrap_or_else(|e| {
            log::warn!(error:% = e; "could not read a tool's output: {{error}}");
            None
        })
    }

    /// Each chat's replies with token counts, by chat id, as `(message id, when, usage)`: from
    /// memory for a whole chat, and from the database for a light one, which holds few of them.
    pub(crate) fn usage_by_chat(&self) -> HashMap<String, Vec<(String, u64, TokenUsage)>> {
        let inner = self.lock();
        let stored = inner
            .conn
            .prepare(
                "SELECT chat_id, id, coalesce(finished_at, created_at), usage FROM messages
                 WHERE usage IS NOT NULL ORDER BY chat_id, position",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |r| {
                    let usage: Option<TokenUsage> =
                        serde_json::from_str(r.get_ref(3)?.as_str()?).ok();
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, u64>(2)?,
                        usage,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            });
        let mut by_chat: HashMap<String, Vec<(String, u64, TokenUsage)>> = HashMap::new();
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
        // A whole chat may hold replies not yet written.
        for held in inner.chats.iter().filter(|held| held.whole) {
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
        }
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
}
