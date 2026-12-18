//! The chat's panel: Quilt split panes with the chat in its center, the details in its right
//! dock and the terminals and logs in its bottom dock.

use gpui::{
    AnyView, App, Div, FocusHandle, Focusable, Stateful, StyleRefinement, Window, div, prelude::*,
};

use crate::window::Workspace;

impl Workspace {
    /// The dock area holding the open chat, its details and the dock under it.
    pub(super) fn chat_panel(&self, cx: &Context<Self>) -> Stateful<Div> {
        div()
            .id("panels.chat")
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.chat_dock.layout(&self.dock, cx))
    }
}

fn chat_layers(backdrop: AnyView, chat: AnyView) -> Div {
    div()
        .relative()
        .flex()
        .size_full()
        .min_w_0()
        .min_h_0()
        .child(backdrop.cached(StyleRefinement::default().absolute().inset_0()))
        .child(chat.cached(StyleRefinement::default().flex_1().min_w_0().min_h_0()))
}

/// The open chat as the center of the dock area. It draws its own header, so the dock area
/// draws no title bar over it, and it neither closes nor zooms.
pub(crate) struct ChatPanel {
    backdrop: AnyView,
    chat: AnyView,
    /// The workspace's own focus, so the dock area handing focus to the chat gives the keys to
    /// the window.
    focus: FocusHandle,
}

impl ChatPanel {
    pub(crate) fn new(backdrop: AnyView, chat: AnyView, focus: FocusHandle) -> Self {
        Self {
            backdrop,
            chat,
            focus,
        }
    }
}

impl Focusable for ChatPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ChatPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        chat_layers(self.backdrop.clone(), self.chat.clone())
    }
}
