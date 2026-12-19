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
use super::chats::{light_facts, light_keeps, load_whole, save_message, slim, slims, without_output};
use crate::core::projects::Folder;
use crate::core::settings::Settings;
use crate::core::chats::{Chat, Message};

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
    /// Whether another Patchwork owns the data, so a reply streaming in the database is shown as
    /// stopped here rather than taken for this one's.
    shared: bool,
}

/// How many chats stay whole when nothing else keeps them so: the one open, a pane beside it,
/// and the one before, so switching back and forth reads nothing.
const WHOLE_CHATS: usize = 3;

/// How long a chat used whole stays so however many others are. Every pane reads its chat on
/// each change, so panes beside each other never take turns reading theirs from disk.
const RECENT: Duration = Duration::from_secs(30);

/// The shortest wait before a message changed in memory is written.
const WRITE_DELAY: Duration = Duration::from_millis(500);

/// The most bytes a second spent on writing a growing message again. Without a limit, a reply of
/// an hour writes gigabytes to keep a few megabytes.
const REWRITE_RATE: u64 = 64 << 10;

/// A chat in memory beside its entry in the chat list, which is made once and dropped
/// whenever the chat is borrowed to be changed.
///
/// A chat not in use is light: it holds only the messages `light_keeps` picks, without tool
/// outputs. It is made whole, with all its messages and their outputs, before it is handed out
/// whole or changed, so no save writes it without them.
#[derive(Debug)]
pub struct Held {
    pub(super) chat: Chat,
    summary: OnceCell<Arc<Chat>>,
    /// Whether all the chat's messages, with their tool outputs, are in memory.
    whole: bool,
    /// When the chat was last used whole.
    used: Instant,
    /// Counts the times the chat was made whole or light, so a read made outside the lock is
    /// installed only if the chat stayed as it was read.
    epoch: u64,
}

impl Held {
    fn new(chat: Chat) -> Self {
        Self {
            chat,
            summary: OnceCell::new(),
            whole: true,
            used: Instant::now(),
            epoch: 0,
        }
    }

    /// A chat from `load_chats`, which holds only the messages a light chat keeps.
    fn light(chat: Chat) -> Self {
        Self {
            whole: false,
            ..Self::new(chat)
        }
    }

    /// Makes the chat whole with `messages`, all of it as stored.
    fn install(&mut self, messages: Vec<Arc<Message>>) {
        self.chat.messages = messages;
        self.summary.take();
        self.whole = true;
        self.epoch += 1;
    }

    /// Drops the messages and tool outputs a light chat does not keep, and keeps those no
    /// longer live `slim`.
    ///
    /// A message another pane still shows stays shared with it: what is kept is a copy.
    fn lighten(&mut self) {
        let facts: Vec<(bool, bool)> = self.chat.messages.iter().map(|m| light_facts(m)).collect();
        let kept: Vec<bool> = light_keeps(&facts).collect();
        let mut live = facts
            .iter()
            .zip(&kept)
            .filter(|(_, kept)| **kept)
            .map(|((_, live), _)| *live);
        let mut keeps = kept.iter().copied();
        self.chat.messages.retain(|_| keeps.next().unwrap_or(true));
        self.chat.messages.shrink_to_fit();
        for message in &mut self.chat.messages {
            if !live.next().unwrap_or(true) {
                if slims(message) {
                    slim(Arc::make_mut(message));
                }
                continue;
            }
            if !message.tools.iter().any(|tool| tool.output.is_some()) {
                continue;
            }
            for tool in &mut Arc::make_mut(message).tools {
                if tool.output.is_some() {
                    *tool = Arc::new(without_output(tool));
                }
            }
        }
        self.summary.take();
        self.whole = false;
        self.epoch += 1;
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

    /// Notes the chat at `index` as just used.
    fn touch(&mut self, index: usize) {
        self.chats[index].used = Instant::now();
    }

    /// Makes the chat at `index` whole, once, and the chats used least light again.
    ///
    /// Done before a chat is handed out whole or changed, so no save writes it without them.
    fn hydrate(&mut self, index: usize) -> rusqlite::Result<()> {
        self.touch(index);
        if self.chats[index].whole {
            return Ok(());
        }
        let mut messages = load_whole(&self.conn, &self.chats[index].id)?;
        if self.shared {
            stop_streaming(&mut messages);
        }
        self.chats[index].install(messages);
        self.lighten_unused();
        Ok(())
    }

    /// Makes light every whole chat past the `WHOLE_CHATS` used last and not used within
    /// `RECENT`, but for one with a reply streaming or a message not yet written: memory is all
    /// of those there is.
    fn lighten_unused(&mut self) {
        let mut whole: Vec<(Instant, usize)> = self
            .chats
            .iter()
            .enumerate()
            .filter(|(_, held)| held.whole && !held.messages.is_empty())
            .filter(|(_, held)| !held.messages.iter().any(|m| m.is_streaming()))
            .filter(|(_, held)| !self.unwritten.keys().any(|(chat, _)| *chat == held.id))
            .map(|(index, held)| (held.used, index))
            .collect();
        if whole.len() <= WHOLE_CHATS {
            return;
        }
        whole.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        for &(used, index) in &whole[WHOLE_CHATS..] {
            if used.elapsed() >= RECENT {
                self.chats[index].lighten();
            }
        }
    }

    /// The index of the chat `id`, made whole.
    fn hydrated(&mut self, id: &str) -> Option<Result<usize, String>> {
        let index = self.chats.iter().position(|t| t.id == id)?;
        Some(self.hydrate(index).map(|()| index).map_err(err))
    }
}

/// Shows the replies still streaming in `messages` as stopped: they belong to another Patchwork.
pub(super) fn stop_streaming(messages: &mut [Arc<Message>]) {
    messages
        .iter_mut()
        .filter(|m| m.is_streaming())
        .for_each(|m| Arc::make_mut(m).status = crate::core::chats::MessageStatus::Cancelled);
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
