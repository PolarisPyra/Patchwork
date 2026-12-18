//! The details beside the chat: the file panel.
//! They are the right dock of the chat's split, which
//! resizes them by their edge; the dock opens while there is something to show.

use gpui::{AnyView, App, FocusHandle, Focusable, Window, div, prelude::*};
use patchwork_ui::theme;

use crate::window::Workspace;

/// The details beside the chat, drawn in the dock area's right dock. The views in it belong to
/// the workspace, which hands them over as they change.
pub(crate) struct DetailsPanel {
    content: Option<AnyView>,
    focus: FocusHandle,
}

impl DetailsPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            content: None,
            focus: cx.focus_handle(),
        }
    }

    /// Shows `content` beside the chat, redrawing only when it changed.
    fn show(&mut self, content: Option<AnyView>, cx: &mut Context<Self>) {
        let id = |v: &Option<AnyView>| v.as_ref().map(AnyView::entity_id);
        if id(&content) == id(&self.content) {
            return;
        }
        self.content = content;
        cx.notify();
    }

    /// Whether there is anything to show.
    pub(super) fn is_empty(&self) -> bool {
        self.content.is_none()
    }
}

impl Focusable for DetailsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DetailsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("panels.details")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .min_h_0()
            .bg(theme(cx).bg_editor)
            .children(
                self.content
                    .clone()
                    .map(|content| div().flex().flex_1().min_w_0().min_h_0().child(content)),
            )
    }
}

impl Workspace {
    /// Hands the details panel what shows beside the chat now, and opens the right dock while
    /// there is something to show and closes it when there is not.
    pub(super) fn sync_details(&mut self, cx: &mut Context<Self>) {
        let content = self.canvas_area(cx);
        let details = self.chat_dock.details.clone();
        details.update(cx, |d, cx| d.show(content, cx));
    }
}
