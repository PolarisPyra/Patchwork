//! Dragging tasks to reorder them in the tree: a task dropped on another goes before it, in that
//! task's folder or at its project's top level, and one dropped on a folder goes last in it.
//! Pinned and favorite tasks keep their own places and neither move nor take a drop.

use gpui::Context;
use patchwork_domain::chats::Chat;
use patchwork_client::AppState;

use crate::sidebar::Sidebar;

/// Whether `c` sits in its project's reorderable list: listed, unpinned, and not a favorite or a
/// subagent's chat.
fn movable(c: &Chat) -> bool {
    c.archived_at.is_none() && c.parent.is_none() && !c.pinned && !c.favorite
}

impl Sidebar {
    /// Whether task `id` may be dropped before `onto`.
    pub(crate) fn can_drop_task(&self, id: &str, onto: &Chat, cx: &gpui::App) -> bool {
        let Some(source) = AppState::get(cx).chats.iter().find(|c| c.id == id) else {
            return false;
        };
        id != onto.id
            && movable(onto)
            && movable(source)
            && !self.core.turn_live(id)
            && (source.project_id == onto.project_id || !self.core.has_worktree_record(id))
    }

    /// Moves task `id` to just before task `onto`, into `onto`'s folder.
    pub(crate) fn drop_task_before(&mut self, id: &str, onto: &str, cx: &mut Context<Self>) {
        self.task_drop_before = None;
        let Some(target) = self.chat_by_id(onto, cx) else {
            return;
        };
        if !self.can_drop_task(id, &target, cx) {
            return;
        }
        self.move_chat(
            id,
            target.project_id.as_deref(),
            target.folder_id.as_deref(),
            Some(onto),
            cx,
        );
    }

    pub(crate) fn drop_task_in_project(&mut self, id: &str, project: &str, cx: &mut Context<Self>) {
        self.move_chat(id, Some(project), None, None, cx);
    }

    pub(crate) fn drop_task_in_unassigned(&mut self, id: &str, cx: &mut Context<Self>) {
        self.move_chat(id, None, None, None, cx);
    }

    /// Moves task `id` to the end of folder `folder` of project `project`.
    pub(crate) fn drop_task_in_folder(
        &mut self,
        id: &str,
        project: &str,
        folder: &str,
        cx: &mut Context<Self>,
    ) {
        self.task_drop_before = None;
        let fits = self.chat_by_id(id, cx).is_some_and(|c| {
            movable(&c)
                && (c.project_id.as_deref() == Some(project) || !self.core.has_worktree_record(id))
        });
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
        self.task_drop_before = None;
        if let Err(e) = self.core.move_chat(id, project, folder, before) {
            log::warn!(error:% = e; "could not move the chat: {{error}}");
            AppState::set_error(cx, Some(format!("Couldn't move the chat. {e}")));
        }
        self.reload(cx);
    }
}
