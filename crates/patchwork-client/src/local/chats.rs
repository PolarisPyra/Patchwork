//! The chats in the store, as the task list reads them.

use std::sync::Arc;

use gpui::{App, BorrowAppContext as _};
use patchwork_domain::chats::Chat;

use super::{AppState, ChatAppsStore, ProjectsStore};

impl AppState {
    /// Reads the chats, the folders and the chat apps again.
    ///
    /// Agents working in any chat bring this about many times a second, most often for a reply
    /// that has said a little more, which no list shows. The new chats are kept each time, but
    /// the views that follow [`AppState::observe`] draw again only when a list would look
    /// different.
    pub fn reload_chats(cx: &mut App) {
        let state = Self::get(cx);
        let chats = state.core.list_chats();
        let folders_version = state.core.folders_version();
        let (projects, projects_same) = if folders_version == state.folders_version {
            (state.projects.clone(), true)
        } else {
            let next = ProjectsStore::read(&state.core);
            let same = next == state.projects;
            (next, same)
        };
        let chat_apps_version = state.core.chat_apps_version();
        let (chat_apps, chat_apps_same) = if chat_apps_version == state.chat_apps_version {
            (state.chat_apps.clone(), true)
        } else {
            let next = ChatAppsStore::read(&state.core);
            let same = next == state.chat_apps;
            (next, same)
        };
        let every = |same: fn(&Arc<Chat>, &Arc<Chat>) -> bool| {
            chats.len() == state.chats.len()
                && chats
                    .iter()
                    .zip(state.chats.iter())
                    .all(|(a, b)| same(a, b))
        };
        let looks_same =
            projects_same && chat_apps_same && every(|a, b| Arc::ptr_eq(a, b) || a.lists_as(b));
        if looks_same
            && folders_version == state.folders_version
            && chat_apps_version == state.chat_apps_version
            && every(Arc::ptr_eq)
        {
            return;
        }
        cx.update_global::<Self, _>(|state, _| {
            state.chats = Arc::new(chats);
            state.projects = projects;
            state.chat_apps = chat_apps;
            state.folders_version = folders_version;
            state.chat_apps_version = chat_apps_version;
            if !looks_same {
                state.revision += 1;
            }
        });
    }

    /// Chat `id` as the task list has it.
    #[must_use]
    pub fn chat(&self, id: &str) -> Option<&Arc<Chat>> {
        self.chats.iter().find(|t| t.id == id)
    }
}
