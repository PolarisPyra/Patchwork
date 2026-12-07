//! Removing projects.

// Rust guideline compliant 2026-10-09

use gpui::{App, BorrowAppContext as _};
use patchwork_protocol::NoParams;
use patchwork_protocol::app::ProjectParams;
use patchwork_protocol::methods::{ListProjects, RemoveProject};

use crate::session::Session;

impl Session {
    pub fn load_projects(cx: &mut App) {
        Self::call::<ListProjects>(NoParams {}, cx, |session, projects| {
            session.projects.list = projects;
            session.projects.loaded = true;
        });
    }

    /// Removes project `project_id` and its chats from the Patchwork; the folder stays on the
    /// computer. The list drops it at once; a failure loads the list again, which brings it back.
    pub fn remove_project(project_id: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.projects.list.retain(|p| p.id != project_id);
            session
                .chats
                .list
                .retain(|c| c.project_id.as_deref() != Some(project_id.as_str()));
        });
        Self::change::<RemoveProject>(ProjectParams { project_id }, cx);
    }
}
