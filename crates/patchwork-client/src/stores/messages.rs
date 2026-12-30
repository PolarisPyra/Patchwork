//! The open chat's messages, and those of the chats opened lately, kept so they open at once.

use std::collections::{HashSet, VecDeque};

use patchwork_protocol::messages::{Message, MessageStatus};
use patchwork_protocol::pushes::{Appended, MessageAppended};

/// How many chats besides the open one keep their messages.
const KEPT: usize = 32;

/// Pagination metadata for a chat's loaded message slice.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryMeta {
    /// Whether older messages remain on the Patchwork before `next_before_id`.
    pub has_more: bool,
    /// Exclusive cursor (oldest loaded message id) for fetching the previous page.
    pub next_before_id: Option<String>,
    /// Whether the loaded slice is partial (paged or restored from the bounded disk cache)
    /// rather than known to represent the full chat history.
    pub partial: bool,
}

/// The open chat's messages, oldest first, and the messages of the chats opened lately.
///
/// Opening a chat shows what was kept for it at once, while the Patchwork's answer brings it up
/// to date; pushes keep the kept chats current too.
#[derive(Debug, Clone, Default)]
pub struct MessagesStore {
    /// The messages, oldest first.
    pub list: Vec<Message>,
    pub generation: u64,
    /// Whether older messages exist on the Patchwork before the start of `list`.
    pub has_more: bool,
    /// Cursor for loading the next older page of the open chat.
    pub next_before_id: Option<String>,
    /// Whether `list` is a partial history fragment rather than a full chat snapshot.
    pub partial: bool,
    /// Whether an older-page request is currently in flight for the open chat.
    pub loading_older: bool,
    /// The chats opened lately, newest first, each with its messages and pagination metadata.
    kept: VecDeque<(String, Vec<Message>, HistoryMeta)>,
}

impl MessagesStore {
    /// Keeps `message` in place of the one with its id, or where its time puts it when it is new.
    pub fn upsert(&mut self, message: Message) {
        upsert(&mut self.list, message);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn replace_open(&mut self, messages: Vec<Message>) {
        self.replace_open_page(messages, HistoryMeta::default());
    }

    /// Replaces the open chat's messages with a page and updates its pagination metadata.
    pub fn replace_open_page(&mut self, messages: Vec<Message>, meta: HistoryMeta) {
        let meta_changed = self.has_more != meta.has_more
            || self.next_before_id != meta.next_before_id
            || self.partial != meta.partial;
        if self.list != messages || meta_changed {
            self.list = messages;
            self.has_more = meta.has_more;
            self.next_before_id = meta.next_before_id;
            self.partial = meta.partial;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Prepends an older page before the existing messages without disturbing live tail messages
    /// or introducing duplicate message IDs.
    pub fn prepend_older_page(
        &mut self,
        chat_id: &str,
        open: bool,
        older: Vec<Message>,
        meta: HistoryMeta,
    ) {
        if open {
            prepend_unique(&mut self.list, older);
            self.has_more = meta.has_more;
            self.next_before_id = meta.next_before_id;
            self.partial = meta.has_more;
            self.loading_older = false;
            self.generation = self.generation.wrapping_add(1);
        } else if let Some((_, list, kept_meta)) =
            self.kept.iter_mut().find(|(id, _, _)| id == chat_id)
        {
            prepend_unique(list, older);
            kept_meta.has_more = meta.has_more;
            kept_meta.next_before_id = meta.next_before_id;
            kept_meta.partial = meta.has_more;
        }
    }

    /// Keeps `message` among chat `chat_id`'s kept messages, when that chat has some.
    pub fn upsert_kept(&mut self, message: Message) {
        if let Some((_, list, _)) = self
            .kept
            .iter_mut()
            .find(|(id, _, _)| *id == message.chat_id)
        {
            upsert(list, message);
        }
    }

    /// Adds the text `appended` has to its message, in the open chat when `open` and else among
    /// its chat's kept messages. A chat with nothing kept has nothing to add to, which is as
    /// good as having the text.
    pub fn append(&mut self, open: bool, appended: &MessageAppended) -> Appended {
        let list = if open {
            &mut self.list
        } else {
            let kept = self
                .kept
                .iter_mut()
                .find(|(id, _, _)| *id == appended.chat_id);
            match kept {
                Some((_, list, _)) => list,
                None => return Appended::Had,
            }
        };
        // A streaming message is the last or near it.
        match list.iter_mut().rev().find(|m| m.id == appended.id) {
            Some(message) => {
                let outcome = appended.apply(message);
                if open && outcome == Appended::Added {
                    self.generation = self.generation.wrapping_add(1);
                }
                outcome
            }
            None => Appended::Missed,
        }
    }

    /// Forgets what was kept for every chat.
    pub fn forget_kept(&mut self) {
        self.kept.clear();
    }

    /// Drops message `id`, from the open chat and from the kept ones.
    pub fn remove(&mut self, id: &str) {
        let before = self.list.len();
        self.list.retain(|m| m.id != id);
        if self.list.len() != before {
            self.generation = self.generation.wrapping_add(1);
        }
        for (_, list, _) in &mut self.kept {
            list.retain(|m| m.id != id);
        }
    }

    /// Drops every message of the open chat.
    pub fn clear(&mut self) {
        let had = !self.list.is_empty()
            || self.has_more
            || self.next_before_id.is_some()
            || self.partial
            || self.loading_older;
        if had {
            self.list.clear();
            self.has_more = false;
            self.next_before_id = None;
            self.partial = false;
            self.loading_older = false;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Puts the open chat's messages away under `chat_id`, the chat that was open, and shows
    /// `next`'s kept messages, or none.
    pub fn switch(&mut self, chat_id: Option<&str>, next: Option<&str>) {
        let list = std::mem::take(&mut self.list);
        let meta = HistoryMeta {
            has_more: self.has_more,
            next_before_id: self.next_before_id.take(),
            partial: self.partial,
        };
        self.has_more = false;
        self.partial = false;
        self.loading_older = false;
        if let Some(id) = chat_id {
            self.keep_page(id, list, meta);
        }
        if let Some(next) = next
            && let Some(at) = self.kept.iter().position(|(id, _, _)| id == next)
            && let Some((_, list, meta)) = self.kept.remove(at)
        {
            self.list = list;
            self.has_more = meta.has_more;
            self.next_before_id = meta.next_before_id;
            self.partial = meta.partial;
        }
        self.generation = self.generation.wrapping_add(1);
    }

    /// Keeps `messages` as chat `chat_id`'s full history, the newest kept.
    pub fn keep(&mut self, chat_id: &str, messages: Vec<Message>) {
        self.keep_page(chat_id, messages, HistoryMeta::default());
    }

    /// Keeps `messages` and pagination `meta` for chat `chat_id`.
    pub fn keep_page(&mut self, chat_id: &str, messages: Vec<Message>, meta: HistoryMeta) {
        self.kept.retain(|(id, _, _)| id != chat_id);
        self.kept.push_front((chat_id.to_string(), messages, meta));
        self.kept.truncate(KEPT);
    }

    /// Keeps messages restored from the bounded disk cache, marked partial so a cached tail
    /// fragment is never mistaken for a complete history.
    pub fn keep_partial_cached(&mut self, chat_id: &str, messages: Vec<Message>) {
        self.keep_page(
            chat_id,
            messages,
            HistoryMeta {
                has_more: false,
                next_before_id: None,
                partial: true,
            },
        );
    }

    /// Whether chat `chat_id` has messages kept.
    #[must_use]
    pub fn has_kept(&self, chat_id: &str) -> bool {
        self.kept.iter().any(|(id, _, _)| id == chat_id)
    }

    /// Forgets what was kept for chat `chat_id`.
    pub fn forget(&mut self, chat_id: &str) {
        self.kept.retain(|(id, _, _)| id != chat_id);
    }
}

/// Prepends `older` messages before `list`, skipping any message ID already in `list`.
fn prepend_unique(list: &mut Vec<Message>, older: Vec<Message>) {
    if older.is_empty() {
        return;
    }
    let existing: HashSet<String> = list.iter().map(|m| m.id.clone()).collect();
    let mut combined: Vec<Message> = older
        .into_iter()
        .filter(|m| !existing.contains(&m.id))
        .collect();
    if combined.is_empty() {
        return;
    }
    combined.append(list);
    *list = combined;
}

/// Keeps `message` in `list` in place of the one with its id. A new one goes after every
/// message made no later than it, so one that comes late still lands before its reply.
///
/// A message leaving the queue goes to the end, and one put back goes before the queued messages
/// made after it, as the Patchwork orders them.
fn upsert(list: &mut Vec<Message>, message: Message) {
    if let Some(from) = list.iter().position(|m| m.id == message.id) {
        let queued = message.status == MessageStatus::Queued;
        if queued == (list[from].status == MessageStatus::Queued) {
            list[from] = message;
            return;
        }
        list.remove(from);
        let to = if queued {
            list[..from]
                .iter()
                .position(|m| {
                    m.status == MessageStatus::Queued && m.created_at > message.created_at
                })
                .unwrap_or(from)
        } else {
            list.len()
        };
        list.insert(to, message);
        return;
    }
    let at = list
        .iter()
        .rposition(|m| m.created_at <= message.created_at)
        .map_or(0, |last| last + 1);
    list.insert(at, message);
}
