//! Granular settings as the window drives them: opening the card on a chat or a project, and
//! restoring focus when it closes.

use patchwork_client::AppState;
use patchwork_ui::logos::AGENT_KINDS;
use std::sync::Arc;

use crate::dialogs::granular::{GranularDialog, GranularEvent, GranularScope};
use gpui::{Focusable, Window, prelude::*};
use quilt::overlay::DialogExt as _;

use crate::window::Workspace;

impl Workspace {
    /// Opens the granular settings of a chat or a project.
    pub fn open_granular_dialog(
        &mut self,
        scope: GranularScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let composer = self.composer.read(cx);
        let models = AGENT_KINDS
            .into_iter()
            .filter_map(|kind| Some((kind, composer.models_of(kind)?.to_vec())))
            .collect();
        let Some(dialog) = GranularDialog::open(
            Arc::clone(&self.core),
            (*AppState::get(cx).settings).clone(),
            models,
            scope,
            window,
            cx,
        ) else {
            return;
        };
        cx.subscribe_in(&dialog, window, |this, _, e: &GranularEvent, window, cx| {
            let GranularEvent::Closed { scope } = e.clone();
            this.granular_closed(&scope, window, cx);
        })
        .detach();
        self.dialogs_mut(cx, |d| d.granular = Some(dialog));
        cx.notify();
    }

    /// Drops the closed card and restores focus to the open chat or workspace.
    fn granular_closed(
        &mut self,
        scope: &GranularScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.dialogs_mut(cx, |d| d.granular.take()) else {
            return;
        };
        if dialog.read(cx).is_shown() {
            window.close_dialog(cx);
        }
        self.reload(cx);
        let open = self.chat.as_ref().map(|t| t.id.as_str());
        if matches!(scope, GranularScope::Chat(id) if open == Some(id.as_str())) {
            let editor = self.composer.read(cx).editor.clone();
            window.focus(&editor.read(cx).focus_handle(cx), cx);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }
}
