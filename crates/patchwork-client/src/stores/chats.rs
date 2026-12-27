//! The chats a client lists, and which one is open.

use std::collections::HashSet;

use patchwork_protocol::chats::{Chat, ChatStatus, NewChatParams};

/// Every chat a person started, in the Patchwork's order, and the one whose messages are loaded.
#[derive(Debug, Clone, Default)]
pub struct ChatsStore {
    /// Every chat, in the Patchwork's order.
    pub list: Vec<Chat>,
    /// The chat whose messages are loaded.
    pub open: Option<String>,
    /// A chat begun here that the Patchwork has not made yet; the first message makes it.
    pub draft: Option<Draft>,
    local_unread: HashSet<String>,
}

/// A chat begun on this device and not made yet, so one left empty leaves nothing behind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    /// The project the chat is made in; `None` for no project.
    pub project_id: Option<String>,
    pub folder_id: Option<String>,
    /// The agent's id the chat is made on; the Patchwork's default when `None`.
    pub agent: Option<String>,
    /// The model the chat is made on; the agent's default when `None`.
    pub model: Option<String>,
    /// The thinking level the chat is made with; the model's default when `None`.
    pub effort: Option<String>,
}

impl Draft {
    /// The parameters that make this draft's chat.
    #[must_use]
    pub(crate) fn new_chat_params(&self) -> NewChatParams {
        NewChatParams {
            project_id: self.project_id.clone(),
            folder_id: self.folder_id.clone(),
            agent: self.agent.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            ..NewChatParams::default()
        }
    }
}

impl ChatsStore {
    /// The open chat, when there is one.
    #[must_use]
    pub fn open_chat(&self) -> Option<&Chat> {
        let id = self.open.as_deref()?;
        self.find(id)
    }

    /// Chat `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&Chat> {
        self.list.iter().find(|c| c.id == id)
    }

    /// Whether chat `id` is the open one.
    #[must_use]
    pub fn is_open(&self, id: &str) -> bool {
        self.open.as_deref() == Some(id)
    }

    /// Keeps `chat` in place of the one with its id, or first when it is new.
    pub fn upsert(&mut self, chat: Chat) {
        match self.list.iter_mut().find(|c| c.id == chat.id) {
            Some(kept) => *kept = chat,
            None => self.list.insert(0, chat),
        }
    }

    /// Drops chat `id`, and closes it when it is open. Returns whether it was open.
    pub fn remove(&mut self, id: &str) -> bool {
        self.local_unread.remove(id);
        self.list.retain(|c| c.id != id);
        self.close(id)
    }

    pub(crate) fn clear_local_unread(&mut self, id: &str) -> bool {
        self.local_unread.remove(id)
    }

    pub(crate) fn reconcile_unread(&mut self, chat: &mut Chat) {
        if chat.unread || chat.status == ChatStatus::Running || chat.archived_at.is_some() {
            self.local_unread.remove(&chat.id);
            return;
        }
        let finished = self
            .find(&chat.id)
            .is_some_and(|prev| prev.status == ChatStatus::Running);
        if finished {
            self.local_unread.insert(chat.id.clone());
        }
        if self.local_unread.contains(&chat.id) {
            chat.unread = true;
        }
    }

    pub(crate) fn replace(&mut self, mut chats: Vec<Chat>) {
        let was_running: HashSet<String> = self
            .list
            .iter()
            .filter(|c| c.status == ChatStatus::Running)
            .map(|c| c.id.clone())
            .collect();
        let mut keep = HashSet::new();
        for chat in &mut chats {
            if self.is_open(&chat.id) {
                chat.unread = false;
                continue;
            }
            if chat.unread || chat.status == ChatStatus::Running || chat.archived_at.is_some() {
                continue;
            }
            if was_running.contains(&chat.id) || self.local_unread.contains(&chat.id) {
                keep.insert(chat.id.clone());
                chat.unread = true;
            }
        }
        self.local_unread = keep;
        self.list = chats;
    }

    /// Closes chat `id` when it is the open one. Returns whether it was.
    pub fn close(&mut self, id: &str) -> bool {
        let was_open = self.is_open(id);
        if was_open {
            self.open = None;
        }
        was_open
    }

    /// Applies `change` to chat `id` in place. Returns whether the chat is listed.
    pub fn update(&mut self, id: &str, change: impl FnOnce(&mut Chat)) -> bool {
        self.list
            .iter_mut()
            .find(|c| c.id == id)
            .map(change)
            .is_some()
    }
}
