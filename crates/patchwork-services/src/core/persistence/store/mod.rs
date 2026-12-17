//! The `Store`: everything is also kept in memory. Reads come from the cache, and every
//! change is written through to the database before it is visible. Writes for a chat only
//! touch its row and the messages that actually changed, since a streaming turn updates its
//! message on every event.

mod codec;
mod copy;
mod open;
mod read;
mod state;
mod write;

use std::cell::OnceCell;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use rusqlite::Connection;
use super::chats::{load_outputs, save_message};
use crate::core::projects::Folder;
use crate::core::settings::Settings;
use crate::core::chats::Chat;

pub(super) use codec::{dec, decode_list, enc, err, from_json, json};
pub(crate) use open::DB_FILE;

#[derive(Debug)]
pub struct Store {
    inner: Mutex<Inner>,
    /// The lock on the data folder, held while this is the first Patchwork using it. A second
    /// one running beside it holds none.
    owner: Option<std::fs::File>,
    /// The chats whose goal was being pursued when the last session closed, and so was paused
    /// as this one opened.
    goals_cut_off: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Inner {
    pub(super) conn: Connection,
    pub(super) settings: Settings,
    pub(super) chats: Vec<Held>,
    pub(super) folders: Vec<Folder>,
    /// Messages changed in memory and not yet written, by chat and message id, with when each
    /// was first left unwritten.
    unwritten: HashMap<(String, String), Instant>,
    /// How long the last deferred write took, so a long message is written less often.
    write_cost: Duration,
    /// When each unfinished message was last written, by chat and message id, and its row's size.
    rewrites: HashMap<(String, String), (Instant, usize)>,
}

/// The shortest wait before a message changed in memory is written.
const WRITE_DELAY: Duration = Duration::from_millis(500);

/// The most bytes a second spent on writing a growing message again. Without a limit, a reply of
/// an hour writes gigabytes to keep a few megabytes.
const REWRITE_RATE: u64 = 64 << 10;

/// A chat in memory beside its entry in the chat list, which is made once and dropped
/// whenever the chat is borrowed to be changed.
///
/// A chat read from the database holds no tool outputs until it is first opened or changed.
#[derive(Debug)]
pub struct Held {
    pub(super) chat: Chat,
    summary: OnceCell<Arc<Chat>>,
    /// Whether the chat's tool outputs are in memory.
    outputs: bool,
    /// Only unmodified outputs read from SQLite may be discarded on a chat switch.
    cached_outputs: bool,
}

impl Held {
    fn new(chat: Chat) -> Self {
        Self {
            chat,
            summary: OnceCell::new(),
            outputs: true,
            cached_outputs: false,
        }
    }

    fn release_cached_outputs(&mut self) {
        if !self.cached_outputs {
            return;
        }
        self.summary.take();
        let mut shared = false;
        for message in &mut self.chat.messages {
            if !message.tools.iter().any(|tool| tool.output.is_some()) {
                continue;
            }
            // Another pane can still be showing this message. Never copy its
            // entire transcript just to evict a cache entry.
            if Arc::strong_count(message) > 1 {
                shared = true;
                continue;
            }
            for tool in &mut Arc::make_mut(message).tools {
                tool.output = None;
            }
            self.outputs = false;
        }
        self.cached_outputs = shared;
    }

    /// A chat from `load_chats`, whose tool outputs are still in the database.
    fn stripped(chat: Chat) -> Self {
        Self {
            outputs: false,
            ..Self::new(chat)
        }
    }
}

impl Inner {
    /// Whether the message at `key` can be written again without passing `REWRITE_RATE`.
    fn may_rewrite(&self, key: &(String, String)) -> bool {
        self.rewrites.get(key).is_none_or(|(at, size)| {
            at.elapsed() >= Duration::from_millis(*size as u64 * 1000 / REWRITE_RATE)
        })
    }

    /// Notes that the message at `key` was written as a row of `size` bytes.
    fn note_write(&mut self, key: (String, String), size: usize, finished: bool) {
        if finished {
            self.rewrites.remove(&key);
        } else {
            self.rewrites.insert(key, (Instant::now(), size));
        }
    }

    /// Reads the tool outputs of the chat at `index` into memory, once.
    ///
    /// Done before a chat is handed out whole or changed, so no save writes it without them.
    fn hydrate(&mut self, index: usize) -> rusqlite::Result<()> {
        let held = &mut self.chats[index];
        if held.outputs {
            return Ok(());
        }
        load_outputs(&self.conn, held)?;
        held.outputs = true;
        held.cached_outputs = true;
        Ok(())
    }

    /// The index of the chat `id`, with its tool outputs read in.
    fn hydrated(&mut self, id: &str) -> Option<Result<usize, String>> {
        let index = self.chats.iter().position(|t| t.id == id)?;
        Some(self.hydrate(index).map(|()| index).map_err(err))
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        let unwritten: Vec<(String, String)> = self.unwritten.drain().map(|(key, _)| key).collect();
        let Ok(tx) = self.conn.transaction() else {
            return;
        };
        for (id, message_id) in unwritten {
            let Some(chat) = self.chats.iter().find(|t| t.id == id) else {
                continue;
            };
            let Some((position, message)) = chat
                .messages
                .iter()
                .enumerate()
                .find(|(_, m)| m.id == message_id)
            else {
                continue;
            };
            if let Err(e) = save_message(&tx, &id, position, message) {
                log::warn!(chat:% = id, error:% = e; "could not save a message of {{chat}}: {{error}}");
            }
        }
        if let Err(e) = tx.commit() {
            log::warn!(error:% = e; "could not save the messages left unsaved: {{error}}");
        }
    }
}

impl Deref for Held {
    type Target = Chat;

    fn deref(&self) -> &Chat {
        &self.chat
    }
}

impl DerefMut for Held {
    fn deref_mut(&mut self) -> &mut Chat {
        self.cached_outputs = false;
        self.summary.take();
        &mut self.chat
    }
}

impl Store {
    /// The database file, or None for one kept in memory.
    pub(crate) fn database_path(&self) -> Option<std::path::PathBuf> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .conn
            .path()
            .filter(|p| !p.is_empty())
            .map(std::path::PathBuf::from)
    }
}
