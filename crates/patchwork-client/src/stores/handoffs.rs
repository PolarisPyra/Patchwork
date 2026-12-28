//! The handoff briefs of the chats brought into a message, as the Patchwork writes them.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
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
#[derive(Debug, Clone, Default)]
pub struct HandoffsStore {
    by_chat: HashMap<String, HandoffState>,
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

    pub(crate) fn set(&mut self, chat_id: String, state: HandoffState) {
        self.by_chat.insert(chat_id, state);
    }
}
