//! What each task's worktree needs from the user, which the sidebar marks on the task's row.

use crate::window::Workspace;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui::Context;
use patchwork_client::AppState;
use patchwork_services::platform::now_ms;

/// The chat snapshot and optional 3-second busy-poll bucket from the last worktree marks read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorktreeMarksKey {
    /// Hash of each chat's id, message count, and busy flag.
    chats: u64,
    /// The 3-second poll bucket while any chat is busy; `None` when idle.
    busy_bucket: Option<u64>,
}

impl Workspace {
    /// Reads what each task's worktree needs from the user off the main thread, when a task
    /// changed since they were last read.
    pub(crate) fn load_worktree_marks(&mut self, cx: &mut Context<Self>) {
        let mut hasher = DefaultHasher::new();
        let mut any_busy = false;
        for th in AppState::get(cx).chats.iter() {
            (&th.id, th.messages.len(), th.is_busy()).hash(&mut hasher);
            any_busy |= th.is_busy();
        }
        let key = WorktreeMarksKey {
            chats: hasher.finish(),
            // A running turn changes files without adding messages, so its marks are read again
            // every few seconds while it updates.
            busy_bucket: any_busy.then(|| now_ms() / 3000),
        };
        if self.worktree_marks_key == Some(key) {
            return;
        }
        // Only a 3-second busy-chat poll tick skips remote fetches; initial load, chat/turn
        // changes, and explicit reloads (focus, 60s timer, worktree actions) fetch the remote.
        let fetch = self
            .worktree_marks_key
            .is_none_or(|prev| prev.chats != key.chats);
        self.worktree_marks_key = Some(key);
        let core = Arc::clone(&self.core);
        patchwork_ui::tasks::off_thread(
            cx,
            move || {
                if fetch {
                    core.worktree_marks()
                } else {
                    core.worktree_marks_local()
                }
            },
            move |this, marks, cx| {
                if this.worktree_marks != marks {
                    this.worktree_marks = marks;
                    cx.notify();
                }
            },
        );
    }

    /// Reads the worktree marks again, whatever was read before.
    pub(crate) fn reload_worktree_marks(&mut self, cx: &mut Context<Self>) {
        self.worktree_marks_key = None;
        self.load_worktree_marks(cx);
    }
}
