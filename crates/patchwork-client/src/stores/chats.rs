//! The chats a client lists, and which one is open.

// Rust guideline compliant 2026-10-09

use patchwork_protocol::chats::Chat;

/// Every chat a person started, in the Patchwork's order, and the one whose messages are loaded.
#[derive(Debug, Clone, Default)]
pub struct ChatsStore {
    /// Every chat, in the Patchwork's order.
    pub list: Vec<Chat>,
    /// The chat whose messages are loaded.
    pub open: Option<String>,
    /// A chat begun here that the Patchwork has not made yet; the first message makes it.
    pub draft: Option<Draft>,
}

/// A chat begun on this device and not made yet, so one left empty leaves nothing behind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Draft {
    /// The project the chat is made in; `None` for no project.
    pub project_id: Option<String>,
    /// The agent's id the chat is made on; the Patchwork's default when `None`.
    pub agent: Option<String>,
    /// The model the chat is made on; the agent's default when `None`.
    pub model: Option<String>,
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
        self.list.retain(|c| c.id != id);
        self.close(id)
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

#[cfg(test)]
mod tests {
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};

    use super::ChatsStore;

    fn chat(id: &str) -> Chat {
        Chat {
            id: id.to_string(),
            project_id: None,
            title: id.to_string(),
            agent: "claude".to_string(),
            model: None,
            access_mode: AccessMode::default(),
            session_id: None,
            effort: None,
            status: ChatStatus::Idle,
            position: 0,
            created_at: 0,
            updated_at: 0,
            archived_at: None,
            pinned: false,
            worktree_path: None,
            branch: None,
            checkpoint_ref: None,
            run_of: None,
        }
    }

    #[test]
    fn closing_a_chat_that_is_not_open_leaves_the_open_one() {
        let mut store = ChatsStore {
            list: vec![chat("a"), chat("b")],
            open: Some("a".to_string()),
            draft: None,
        };
        assert!(!store.close("b"));
        assert_eq!(store.open.as_deref(), Some("a"));
        assert!(store.close("a"));
        assert_eq!(store.open, None);
    }

    #[test]
    fn an_update_changes_only_the_named_chat() {
        let mut store = ChatsStore {
            list: vec![chat("a"), chat("b")],
            open: None,
            draft: None,
        };
        assert!(store.update("b", |c| c.pinned = true));
        assert!(!store.list[0].pinned);
        assert!(store.list[1].pinned);
        assert!(!store.update("gone", |c| c.pinned = true));
    }
}
