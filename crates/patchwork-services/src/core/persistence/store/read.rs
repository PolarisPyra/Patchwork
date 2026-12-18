use std::sync::Arc;
use rusqlite::{Connection, OpenFlags};
use super::super::chats::{fill_outputs, read_outputs};
use crate::core::chats::Chat;
use super::{Held, Store};

impl Store {
    /// A copy of every chat. A chat not yet opened has no tool outputs.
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

    /// Runs `f` over the chats without copying them. A chat not yet opened has no tool outputs.
    pub fn with_chats<R>(&self, f: impl FnOnce(&[Held]) -> R) -> R {
        f(&self.lock().chats)
    }

    /// A copy of the chat `id`, with its tool outputs.
    pub fn chat(&self, id: &str) -> Option<Chat> {
        self.with_chat(id, Chat::clone)
    }

    /// Runs `f` over the chat `id`, with its tool outputs, without copying it. The store is
    /// held while `f` runs, so `f` takes what it needs and leaves the work for after.
    pub fn with_chat<R>(&self, id: &str, f: impl FnOnce(&Chat) -> R) -> Option<R> {
        let mut inner = self.lock();
        let index = match inner.hydrated(id)? {
            Ok(index) => index,
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the tool outputs of {{chat}}: {{error}}");
                inner.chats.iter().position(|t| t.id == id)?
            }
        };
        Some(f(&inner.chats[index].chat))
    }

    /// A copy of the chat `id` as it is held, and whether its tool outputs are in it.
    ///
    /// Never reads the database, so it is quick enough for the UI thread; a chat not yet
    /// opened comes without its tool outputs until [`Self::read_outputs`] has run.
    pub fn chat_as_held(&self, id: &str) -> Option<(Chat, bool)> {
        let inner = self.lock();
        let held = inner.chats.iter().find(|t| t.id == id)?;
        Some((held.chat.clone(), held.outputs))
    }

    /// Reads the tool outputs of the chat `id` into memory, once, on a database connection of
    /// its own.
    ///
    /// The store stays free while the outputs load, so this is the way to open a chat from off
    /// the UI thread without the UI waiting on the store meanwhile.
    pub fn read_outputs(&self, id: &str) -> Option<Chat> {
        let path = {
            let inner = self.lock();
            let held = inner.chats.iter().find(|t| t.id == id)?;
            if held.outputs {
                return Some(held.chat.clone());
            }
            inner.conn.path().map(std::path::PathBuf::from)
        };
        // An in-memory database has no path, and is read through the store's own connection.
        let Some(path) = path.filter(|p| !p.as_os_str().is_empty()) else {
            return self.chat(id);
        };
        let saved = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|conn| read_outputs(&conn, id));
        let saved = match saved {
            Ok(saved) => saved,
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the tool outputs of {{chat}}: {{error}}");
                return None;
            }
        };
        let mut inner = self.lock();
        if let Some(held) = inner.chats.iter_mut().find(|t| t.id == id)
            && !held.outputs
        {
            // Only calls still without an output take one, so one set meanwhile is kept.
            fill_outputs(held, saved);
            held.outputs = true;
            held.cached_outputs = true;
            for other in &mut inner.chats {
                if other.id != id {
                    other.release_cached_outputs();
                }
            }
        }
        // Pin the loaded messages until the receiving pane takes its own snapshot.
        inner
            .chats
            .iter()
            .find(|t| t.id == id)
            .map(|held| held.chat.clone())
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
