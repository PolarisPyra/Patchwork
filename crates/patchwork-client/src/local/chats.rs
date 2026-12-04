//! The chats in the store, as the task list reads them.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use patchwork_model::chats::Chat;

use super::AppState;

impl AppState {
    /// Reads the chats, the folders and the chat apps again.
    pub fn reload_chats(&mut self) {
        let chats = self.core.list_chats();
        self.reload_folders();
        self.reload_chat_apps();
        self.chats = Arc::new(chats);
    }

    /// Chat `id` as the task list has it.
    #[must_use]
    pub fn chat(&self, id: &str) -> Option<&Arc<Chat>> {
        self.chats.iter().find(|t| t.id == id)
    }
}
