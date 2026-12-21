//! The handoff briefs of the chats brought into a message, as the Patchwork writes them.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use patchwork_protocol::chats::Handoff;

/// Where one chat's handoff brief stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffState {
    /// A model is writing it, since `since`.
    Writing {
        /// When the ask went out, for the seconds the waiting row counts.
        since: Instant,
    },
    /// It is written.
    Ready(Handoff),
    /// It could not be written, and why.
    Failed(String),
}

/// The briefs asked for, by the id of the chat each is of.
///
/// A brief is checked again just before the message carrying it goes, since the chat may have
/// moved on or the settings may choose another writer since it was written.
#[derive(Debug, Clone, Default)]
pub struct HandoffsStore {
    by_chat: HashMap<String, HandoffState>,
    /// Chats whose brief is being checked for the send waiting on it, or written anew after a
    /// check found it no longer holds.
    checking: HashSet<String>,
    /// Chats whose brief was found to hold for the send waiting on it.
    checked: HashSet<String>,
}

impl HandoffsStore {
    /// Where the brief of chat `chat_id` stands, if it was asked for.
    #[must_use]
    pub fn get(&self, chat_id: &str) -> Option<&HandoffState> {
        self.by_chat.get(chat_id)
    }

    /// Whether the brief of chat `chat_id` is being written now.
    #[must_use]
    pub fn is_writing(&self, chat_id: &str) -> bool {
        matches!(self.get(chat_id), Some(HandoffState::Writing { .. }))
    }

    /// Whether any brief is being written now.
    #[must_use]
    pub fn any_writing(&self) -> bool {
        self.by_chat
            .values()
            .any(|s| matches!(s, HandoffState::Writing { .. }))
    }

    /// Whether the brief of chat `chat_id` is being checked for the send waiting on it.
    #[must_use]
    pub fn is_checking(&self, chat_id: &str) -> bool {
        self.checking.contains(chat_id)
    }

    /// Whether the brief of chat `chat_id` was found to hold for the send waiting on it.
    #[must_use]
    pub fn is_checked(&self, chat_id: &str) -> bool {
        self.checked.contains(chat_id)
    }

    pub(crate) fn set(&mut self, chat_id: String, state: HandoffState) {
        self.by_chat.insert(chat_id, state);
    }

    pub(crate) fn start_check(&mut self, chat_id: String) {
        self.checking.insert(chat_id);
    }

    /// Ends the check of chat `chat_id`, true when it was still wanted.
    pub(crate) fn end_check(&mut self, chat_id: &str) -> bool {
        self.checking.remove(chat_id)
    }

    pub(crate) fn mark_checked(&mut self, chat_id: String) {
        self.checked.insert(chat_id);
    }

    /// Forgets every check, once the send they were for went out or was given back.
    pub(crate) fn forget_checks(&mut self) {
        self.checking.clear();
        self.checked.clear();
    }
}
