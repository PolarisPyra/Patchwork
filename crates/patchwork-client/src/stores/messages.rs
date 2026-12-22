//! The open chat's messages, and those of the chats opened lately, kept so they open at once.

use std::collections::VecDeque;

use patchwork_protocol::messages::{Message, MessageStatus};
use patchwork_protocol::pushes::{Appended, MessageAppended};

/// How many chats besides the open one keep their messages.
const KEPT: usize = 32;

/// The open chat's messages, oldest first, and the messages of the chats opened lately.
///
/// Opening a chat shows what was kept for it at once, while the Patchwork's answer brings it up
/// to date; pushes keep the kept chats current too.
#[derive(Debug, Clone, Default)]
pub struct MessagesStore {
    /// The messages, oldest first.
    pub list: Vec<Message>,
    pub generation: u64,
    /// The chats opened lately, newest first, each with its messages.
    kept: VecDeque<(String, Vec<Message>)>,
}

impl MessagesStore {
    /// Keeps `message` in place of the one with its id, or where its time puts it when it is new.
    pub fn upsert(&mut self, message: Message) {
        upsert(&mut self.list, message);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn replace_open(&mut self, messages: Vec<Message>) {
        if self.list != messages {
            self.list = messages;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Keeps `message` among chat `chat_id`'s kept messages, when that chat has some.
    pub fn upsert_kept(&mut self, message: Message) {
        if let Some((_, list)) = self.kept.iter_mut().find(|(id, _)| *id == message.chat_id) {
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
            let kept = self.kept.iter_mut().find(|(id, _)| *id == appended.chat_id);
            match kept {
                Some((_, list)) => list,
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
        for (_, list) in &mut self.kept {
            list.retain(|m| m.id != id);
        }
    }

    /// Drops every message of the open chat.
    pub fn clear(&mut self) {
        if !self.list.is_empty() {
            self.list.clear();
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Puts the open chat's messages away under `chat_id`, the chat that was open, and shows
    /// `next`'s kept messages, or none.
    pub fn switch(&mut self, chat_id: Option<&str>, next: Option<&str>) {
        let list = std::mem::take(&mut self.list);
        if let Some(id) = chat_id {
            self.keep(id, list);
        }
        if let Some(next) = next
            && let Some(at) = self.kept.iter().position(|(id, _)| id == next)
            && let Some((_, list)) = self.kept.remove(at)
        {
            self.list = list;
        }
        self.generation = self.generation.wrapping_add(1);
    }

    /// Keeps `messages` as chat `chat_id`'s, the newest kept.
    pub fn keep(&mut self, chat_id: &str, messages: Vec<Message>) {
        self.kept.retain(|(id, _)| id != chat_id);
        self.kept.push_front((chat_id.to_string(), messages));
        self.kept.truncate(KEPT);
    }

    #[must_use]
    pub fn kept(&self, chat_id: &str) -> Option<&[Message]> {
        self.kept
            .iter()
            .find(|(id, _)| id == chat_id)
            .map(|(_, list)| list.as_slice())
    }

    /// Whether chat `chat_id` has messages kept.
    #[must_use]
    pub fn has_kept(&self, chat_id: &str) -> bool {
        self.kept.iter().any(|(id, _)| id == chat_id)
    }

    /// Forgets what was kept for chat `chat_id`.
    pub fn forget(&mut self, chat_id: &str) {
        self.kept.retain(|(id, _)| id != chat_id);
    }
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
