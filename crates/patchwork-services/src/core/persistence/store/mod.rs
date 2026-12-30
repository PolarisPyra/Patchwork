//! The `Store`: everything is also kept in memory. Reads come from the cache, and every
//! change is written through to the database before it is visible. Writes for a chat only
//! touch its row and the messages that actually changed, since a streaming turn updates its
//! message on every event.
//!
//! What is in memory and the database have a lock each. The one on memory is held only to read
//! or change it, never for a query, since the UI thread takes it while drawing.

mod codec;
mod copy;
mod db;
mod open;
mod read;
mod state;
mod write;

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use rusqlite::Connection;
use db::Database;
use super::chats::{light_facts, light_keeps, load_whole, save_message, slim, slims, without_output};
use super::settings::PersistedSettings;
use crate::core::projects::Folder;
use crate::core::scheduled::Task;
use crate::core::settings::Settings;
use crate::core::chats::{Chat, Message, ToolCall};
use crate::core::system::Locked;

pub(super) use codec::{dec, decode_list, enc, err, from_json, json};
use state::{DraftCache, GatewayCache};
pub(super) use state::{forget_state, write_state};
pub(crate) use open::DB_FILE;
pub use open::{DatabaseCompaction, DatabaseStorageStats};
pub(crate) use write::{StateChange, UnreadChange};

#[derive(Debug)]
pub struct Store {
    inner: Mutex<Inner>,
    /// Whoever changes what is in memory holds the writer from reading it until the change is
    /// both saved and in memory, so changes come one at a time and in the same order in both.
    /// It is always taken before `inner`, never while holding that.
    database: Database,
    /// The lock on the data folder, held while this is the first Patchwork using it. A second
    /// one running beside it holds none.
    owner: Option<std::fs::File>,
    /// The chats whose goal was being pursued when the last session closed, and so was paused
    /// as this one opened.
    goals_cut_off: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Inner {
    pub(super) settings: Settings,
    pub(super) persisted_settings: PersistedSettings,
    pub(super) chats: Vec<Held>,
    pub(super) folders: Vec<Folder>,
    pub(super) scheduled_tasks: Vec<Task>,
    /// The `app_state` table, but for the settings of chats, which are in their `Chat`.
    state: BTreeMap<String, String>,
    /// Parsed composer draft maps cached from `state`, invalidated on raw state writes.
    drafts: DraftCache,
    /// Parsed gateway lists cached from `state`, invalidated on raw state writes.
    gateway: GatewayCache,
    /// Monotonic version bumped on every folder list mutation.
    pub(super) folders_version: u64,
    /// Monotonic version bumped on persisted gateway binding or dispatcher changes.
    pub(super) chat_apps_state_version: u64,
    /// Monotonic version bumped on persisted task board or worktree state changes.
    pub(super) board_state_version: u64,
    /// Monotonic version bumped on persisted `worktree:` or `worktree-failed:` state changes.
    pub(super) worktree_state_version: u64,
    /// Messages changed in memory and not yet written, by chat and message id, with when each
    /// was first left unwritten.
    unwritten: HashMap<(String, String), Instant>,
    /// How long the last deferred write took, so a long message is written less often.
    write_cost: Duration,
    /// How each unfinished message was last written, by chat and message id.
    rewrites: HashMap<(String, String), Rewrite>,
    /// Whether another Patchwork owns the data, so a reply streaming in the database is shown as
    /// stopped here rather than taken for this one's.
    shared: bool,
}

/// The last write of a message that is still growing.
#[derive(Debug)]
struct Rewrite {
    at: Instant,
    /// The size of its row.
    size: usize,
    /// Weak pointers to tool calls as they were when saved, so unchanged outputs need not be
    /// written again without pinning old uncut tool outputs in memory.
    tools: Vec<Weak<ToolCall>>,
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

    /// Whether all the chat's messages, with their tool outputs, are in memory.
    pub(crate) fn is_whole(&self) -> bool {
        self.whole
    }

    /// Makes the chat whole with `messages`, all of it as stored.
    fn install(&mut self, messages: Vec<Arc<Message>>) {
        self.chat.messages = messages;
        self.summary.take();
        self.whole = true;
        self.epoch += 1;
    }

    /// Puts `chat`, made from this one while it was whole, in its place.
    fn replace(&mut self, chat: Chat) {
        self.chat = chat;
        self.summary.take();
        // Made light meanwhile, so a read of the messages it held then is stale.
        if !self.whole {
            self.whole = true;
            self.epoch += 1;
        }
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
        self.rewrites.get(key).is_none_or(|last| {
            last.at.elapsed() >= Duration::from_millis(last.size as u64 * 1000 / REWRITE_RATE)
        })
    }

    /// The tool calls of the message at `key` whose outputs are saved as they are.
    fn saved_tools(&self, key: &(String, String)) -> Vec<Weak<ToolCall>> {
        self.rewrites
            .get(key)
            .map(|last| last.tools.clone())
            .unwrap_or_default()
    }

    /// Notes that `message`, at `key`, was written as a row of `size` bytes.
    fn note_write(&mut self, key: (String, String), message: &Message, size: usize) {
        if message.finished_at.is_some() || !message.is_streaming() {
            self.rewrites.remove(&key);
        } else {
            let last = Rewrite {
                at: Instant::now(),
                size,
                tools: message.tools.iter().map(Arc::downgrade).collect(),
            };
            self.rewrites.insert(key, last);
        }
    }

    /// Drops deferred write and rewrite tracking for every message of `chat_id`.
    pub(super) fn forget_chat_writes(&mut self, chat_id: &str) {
        self.unwritten.retain(|(chat, _), _| chat != chat_id);
        self.rewrites.retain(|(chat, _), _| chat != chat_id);
    }

    /// Where the chat `id` is among the chats. It stays there while the writer is held.
    fn index(&self, id: &str) -> Option<usize> {
        self.chats.iter().position(|t| t.id == id)
    }

    /// Notes the chat at `index` as just used.
    fn touch(&mut self, index: usize) {
        self.chats[index].used = Instant::now();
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
}

/// Shows the replies still streaming in `messages` as stopped: they belong to another Patchwork.
pub(super) fn stop_streaming(messages: &mut [Arc<Message>]) {
    messages
        .iter_mut()
        .filter(|m| m.is_streaming())
        .for_each(|m| Arc::make_mut(m).status = crate::core::chats::MessageStatus::Cancelled);
}

impl Drop for Store {
    fn drop(&mut self) {
        let mut db = self.database.writer();
        let mut inner = self.inner.locked();
        let unwritten: Vec<(String, String)> =
            inner.unwritten.drain().map(|(key, _)| key).collect();
        let Ok(tx) = db.transaction() else {
            return;
        };
        for (id, message_id) in unwritten {
            let Some(chat) = inner.chats.iter().find(|t| t.id == id) else {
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
    /// The database file.
    pub(crate) fn database_path(&self) -> &std::path::Path {
        self.database.path()
    }

    /// What is in memory with the chat `id` whole, and where that chat is in it. The chats used
    /// least are made light again.
    ///
    /// Done before a chat is handed out whole or changed, so no save writes it without all its
    /// messages. They are read from `conn`, or from a connection of its own for None, and
    /// nothing is held meanwhile, so nobody waits for the read but the caller.
    fn whole(
        &self,
        id: &str,
        conn: Option<&Connection>,
    ) -> Option<Result<(MutexGuard<'_, Inner>, usize), String>> {
        loop {
            let (epoch, shared) = {
                let mut inner = self.lock();
                let index = inner.index(id)?;
                inner.touch(index);
                if inner.chats[index].whole {
                    return Some(Ok((inner, index)));
                }
                (inner.chats[index].epoch, inner.shared)
            };
            let read = match conn {
                Some(conn) => load_whole(conn, id),
                None => self
                    .database
                    .reader()
                    .and_then(|conn| load_whole(&conn, id)),
            };
            let mut messages = match read {
                Ok(messages) => messages,
                Err(e) => return Some(Err(err(e))),
            };
            if shared {
                stop_streaming(&mut messages);
            }
            let mut inner = self.lock();
            let index = inner.index(id)?;
            // A chat made whole meanwhile, and maybe changed and made light again, is newer than
            // what was read.
            if inner.chats[index].epoch == epoch {
                inner.chats[index].install(messages);
                inner.touch(index);
                inner.lighten_unused();
                return Some(Ok((inner, index)));
            }
        }
    }
}
