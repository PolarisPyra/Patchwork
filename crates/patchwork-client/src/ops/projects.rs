//! Listing, pinning, archiving, and removing projects.

use gpui::{App, BorrowAppContext as _};
use patchwork_domain::projects::ProjectSort;
use patchwork_protocol::NoParams;
use patchwork_protocol::app::{ProjectParams, UpdateProjectParams, UpdateSettingsParams};
use patchwork_protocol::methods::{ListProjects, RemoveProject, SetSettings, UpdateProject};

use crate::session::{Session, now_ms};

impl Session {
    pub fn load_projects(cx: &mut App) {
        let target = Self::get(cx)
            .sync_target
            .as_ref()
            .map(|(generation, versions)| (generation.clone(), versions.projects));
        Self::call::<ListProjects>(NoParams {}, cx, move |session, projects| {
            session.projects.list = projects;
            session.projects.loaded = true;
            if let Some((generation, version)) = target {
                session.commit_sync(&generation, |cp| cp.projects = Some(version));
            }
        });
    }

    pub fn set_project_sort(sort: ProjectSort, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.projects.sort = sort;
        });
        Self::change::<SetSettings>(
            UpdateSettingsParams {
                project_sort: Some(sort),
            },
            cx,
        );
    }

    /// Pins or unpins project `project_id` at the top of the project list.
    pub fn pin_project(project_id: String, pinned: bool, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            if let Some(p) = session
                .projects
                .list
                .iter_mut()
                .find(|p| p.id == project_id)
            {
                p.pinned = pinned;
            }
        });
        Self::change::<UpdateProject>(
            UpdateProjectParams {
                project_id,
                pinned: Some(pinned),
                archived: None,
            },
            cx,
        );
    }

    /// Archives or restores project `project_id`.
    pub fn archive_project(project_id: String, archived: bool, cx: &mut App) {
        let at = archived.then(now_ms);
        cx.update_global::<Self, _>(|session, _| {
            if let Some(p) = session
                .projects
                .list
                .iter_mut()
                .find(|p| p.id == project_id)
            {
                p.archived_at = at;
            }
        });
        Self::change::<UpdateProject>(
            UpdateProjectParams {
                project_id,
                pinned: None,
                archived: Some(archived),
            },
            cx,
        );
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
