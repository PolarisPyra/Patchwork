//! Folding projects and folders away in the task tree, and saving which are.

use std::sync::Arc;

use gpui::prelude::*;

use crate::sidebar::Sidebar;

impl Sidebar {
    /// Opens the project or folder `id` if it is folded away, else folds it away.
    pub(crate) fn toggle_collapsed(&mut self, id: &str, cx: &mut Context<Self>) {
        let now_open = self.collapsed.remove(id);
        if !now_open {
            self.collapsed.insert(id.to_owned());
        }
        self.motion
            .toggle_disclosure(id, now_open, cx.reduce_motion());
        self.save_collapsed(cx);
        cx.notify();
    }

    /// Saves which projects and folders are folded away, off the UI thread.
    pub(crate) fn save_collapsed(&self, cx: &gpui::App) {
        let ids: Vec<String> = self.collapsed.iter().cloned().collect();
        let core = Arc::clone(&self.core);
        cx.background_spawn(async move {
            if let Err(e) = core.set_collapsed_sections(&ids) {
                log::warn!(error:% = e; "could not save the open sections: {{error}}");
            }
        })
        .detach();
    }
}
