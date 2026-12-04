//! The open chat's messages, and those of the chats opened lately, kept so they open at once.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;

use patchwork_protocol::messages::Message;
use patchwork_protocol::pushes::{Appended, MessageAppended};

/// How many chats besides the open one keep their messages.
const KEPT: usize = 16;

/// The open chat's messages, oldest first, and the messages of the chats opened lately.
///
/// Opening a chat shows what was kept for it at once, while the Patchwork's answer brings it up
/// to date; pushes keep the kept chats current too.
#[derive(Debug, Clone, Default)]
pub struct MessagesStore {
    /// The messages, oldest first.
    pub list: Vec<Message>,
    /// The chats opened lately, newest first, each with its messages.
    kept: VecDeque<(String, Vec<Message>)>,
}

impl MessagesStore {
    /// Keeps `message` in place of the one with its id, or last when it is new.
    pub fn upsert(&mut self, message: Message) {
        upsert(&mut self.list, message);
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
            Some(message) => appended.apply(message),
            None => Appended::Missed,
        }
    }

    /// Forgets what was kept for every chat.
    pub fn forget_kept(&mut self) {
        self.kept.clear();
    }

    /// Drops message `id`, from the open chat and from the kept ones.
    pub fn remove(&mut self, id: &str) {
        self.list.retain(|m| m.id != id);
        for (_, list) in &mut self.kept {
            list.retain(|m| m.id != id);
        }
    }

    /// Drops every message of the open chat.
    pub fn clear(&mut self) {
        self.list.clear();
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
    }

    /// Keeps `messages` as chat `chat_id`'s, the newest kept.
    pub fn keep(&mut self, chat_id: &str, messages: Vec<Message>) {
        self.kept.retain(|(id, _)| id != chat_id);
        self.kept.push_front((chat_id.to_string(), messages));
        self.kept.truncate(KEPT);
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

/// Keeps `message` in `list` in place of the one with its id, or last when it is new.
fn upsert(list: &mut Vec<Message>, message: Message) {
    match list.iter_mut().find(|m| m.id == message.id) {
        Some(kept) => *kept = message,
        None => list.push(message),
    }
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::messages::{Message, MessageStatus, Role};

    use super::MessagesStore;

    fn message(id: &str, chat_id: &str) -> Message {
        Message {
            id: id.into(),
            chat_id: chat_id.into(),
            role: Role::User,
            parts: Vec::new(),
            status: MessageStatus::Complete,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
            background: Vec::new(),
        }
    }

    #[test]
    fn a_chat_opened_again_shows_its_kept_messages_at_once() {
        let mut store = MessagesStore {
            list: vec![message("1", "a")],
            ..MessagesStore::default()
        };
        store.switch(Some("a"), Some("b"));
        assert!(store.list.is_empty());
        store.upsert(message("2", "b"));
        store.switch(Some("b"), Some("a"));
        assert_eq!(store.list, vec![message("1", "a")]);
        assert!(store.has_kept("b"));
    }

    #[test]
    fn pushes_and_deletions_reach_kept_chats() {
        let mut store = MessagesStore::default();
        store.keep("a", vec![message("1", "a")]);
        store.upsert_kept(message("2", "a"));
        store.upsert_kept(message("3", "z"));
        store.remove("1");
        store.switch(None, Some("a"));
        assert_eq!(store.list, vec![message("2", "a")]);
        store.keep("a", Vec::new());
        store.forget("a");
        assert!(!store.has_kept("a"));
    }

    #[test]
    fn only_the_latest_chats_are_kept() {
        let mut store = MessagesStore::default();
        for i in 0..=super::KEPT {
            store.keep(&i.to_string(), Vec::new());
        }
        assert!(!store.has_kept("0"));
        assert!(store.has_kept(&super::KEPT.to_string()));
    }
}
