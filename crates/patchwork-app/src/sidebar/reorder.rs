//! Dragging tasks to reorder them in the tree: a task dropped on another goes above or below it, in that
//! task's folder or at its project's top level, and one dropped on a folder goes last in it.
//! Pinned and favorite tasks keep their own places and neither move nor take a drop.

use gpui::{Context, SharedString, Window};
use patchwork_domain::chats::Chat;
use patchwork_client::AppState;

use crate::sidebar::Sidebar;

/// Whether `c` sits in its project's reorderable list: listed, unpinned, and not a favorite or a
/// subagent's chat.
fn movable(c: &Chat) -> bool {
    c.archived_at.is_none() && c.parent.is_none() && !c.pinned && !c.favorite
}

#[derive(Clone, Debug)]
pub(crate) struct ProjectDrag {
    pub(crate) project: String,
    pub(crate) name: SharedString,
}

impl Sidebar {
    pub(crate) fn hover_project_drop(
        &mut self,
        drag: &str,
        onto: &str,
        after: Option<bool>,
        window: &mut Window,
        cx: &gpui::App,
    ) {
        let projects = &AppState::get(cx).settings.projects;
        let same_pin = projects
            .iter()
            .find(|p| p.id == drag)
            .zip(projects.iter().find(|p| p.id == onto))
            .is_some_and(|(a, b)| a.pinned == b.pinned);
        let next = after
            .filter(|_| drag != onto && same_pin)
            .map(|after| (onto.to_owned(), after));
        let here = self.project_drop.as_ref().is_some_and(|(id, _)| id == onto);
        if next.is_some() && self.project_drop != next {
            self.project_drop = next;
            window.refresh();
        } else if next.is_none() && here {
            self.project_drop = None;
            window.refresh();
        }
    }

    pub(crate) fn drop_project(
        &mut self,
        id: &str,
        onto: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.refresh();
        let Some((_, after)) = self.project_drop.take().filter(|(p, _)| p == onto) else {
            return;
        };
        if id == onto {
            return;
        }
        let (id, onto) = (id.to_owned(), onto.to_owned());
        self.change(
            "move the project",
            move |core| core.move_project(&id, &onto, after),
            cx,
        );
    }

    /// Whether task `id` may be dropped beside `onto`.
    pub(crate) fn can_drop_task(&self, id: &str, onto: &Chat, cx: &gpui::App) -> bool {
        let Some(source) = AppState::get(cx).chats.iter().find(|c| c.id == id) else {
            return false;
        };
        id != onto.id
            && movable(onto)
            && movable(source)
            && self.stays_if_live(
                id,
                onto.project_id.as_deref(),
                onto.folder_id.as_deref(),
                cx,
            )
            && (source.project_id == onto.project_id || !self.core.has_worktree_record(id))
    }

    /// Whether task `id` may go into folder `folder` of `project` while its turn runs: only
    /// to the list it is in already, so a working task is reordered but never moved out.
    fn stays_if_live(
        &self,
        id: &str,
        project: Option<&str>,
        folder: Option<&str>,
        cx: &gpui::App,
    ) -> bool {
        !self.core.turn_live(id)
            || self.chat_by_id(id, cx).is_some_and(|c| {
                c.project_id.as_deref() == project && c.folder_id.as_deref() == folder
            })
    }

    /// Moves task `id` beside task `onto`, into `onto`'s folder.
    pub(crate) fn drop_task_beside(&mut self, id: &str, onto: &str, cx: &mut Context<Self>) {
        let after = self
            .task_drop
            .take()
            .is_some_and(|(row, after)| row == onto && after);
        let Some(target) = self.chat_by_id(onto, cx) else {
            return;
        };
        if !self.can_drop_task(id, &target, cx) {
            return;
        }
        // The store inserts before a sibling, or appends when there is none.
        let before = if after {
            AppState::get(cx)
                .chats
                .iter()
                .skip_while(|c| c.id != onto)
                .skip(1)
                .find(|c| {
                    c.id != id
                        && movable(c)
                        && c.project_id == target.project_id
                        && c.folder_id == target.folder_id
                })
                .map(|c| c.id.clone())
        } else {
            Some(onto.to_owned())
        };
        self.move_chat(
            id,
            target.project_id.as_deref(),
            target.folder_id.as_deref(),
            before.as_deref(),
            cx,
        );
    }

    pub(crate) fn drop_task_in_project(&mut self, id: &str, project: &str, cx: &mut Context<Self>) {
        if self.stays_if_live(id, Some(project), None, cx) {
            self.move_chat(id, Some(project), None, None, cx);
        } else {
            self.task_drop = None;
        }
    }

    pub(crate) fn drop_task_in_unassigned(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.stays_if_live(id, None, None, cx) {
            self.move_chat(id, None, None, None, cx);
        } else {
            self.task_drop = None;
        }
    }

    /// Moves task `id` to the end of folder `folder` of project `project`.
    pub(crate) fn drop_task_in_folder(
        &mut self,
        id: &str,
        project: &str,
        folder: &str,
        cx: &mut Context<Self>,
    ) {
        self.task_drop = None;
        let fits = self.chat_by_id(id, cx).is_some_and(|c| {
            movable(&c)
                && (c.project_id.as_deref() == Some(project) || !self.core.has_worktree_record(id))
        }) && self.stays_if_live(id, Some(project), Some(folder), cx);
        if !fits {
            return;
        }
        self.move_chat(id, Some(project), Some(folder), None, cx);
    }

    fn move_chat(
        &mut self,
        id: &str,
        project: Option<&str>,
        folder: Option<&str>,
        before: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.task_drop = None;
        if let Err(e) = self.core.move_chat(id, project, folder, before) {
            log::warn!(error:% = e; "could not move the chat: {{error}}");
            AppState::set_error(cx, Some(format!("Couldn't move the chat. {e}")));
        }
        self.reload(cx);
    }
}
