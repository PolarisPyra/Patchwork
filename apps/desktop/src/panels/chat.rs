//! The chat's panel: gpui-kit's dock area with the chat in its center, the details in its right
//! dock and the terminals and logs in its bottom dock.

// Rust guideline compliant 2026-11-28

use gpui::component::dock::{BasePanel, Panel, PanelControl, PanelEvent};
use gpui::{
    AnyView, App, Div, EventEmitter, FocusHandle, Focusable, Stateful, StyleRefinement, Window,
    div, prelude::*,
};

use crate::window::Workspace;

impl Workspace {
    /// The dock area holding the open chat, its details and the dock under it.
    pub(super) fn chat_panel(&self) -> Stateful<Div> {
        div()
            .id("panels.chat")
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.chat_dock.area.clone())
    }

    /// The chat over its background, each its own cached view: a moving backdrop redraws only
    /// itself and reuses the chat's last frame.
    pub(crate) fn chat_layers(&self) -> Div {
        chat_layers(
            self.backdrop_region.clone().into(),
            self.chat_view.clone().into(),
        )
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

impl EventEmitter<PanelEvent> for ChatPanel {}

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

impl BasePanel for ChatPanel {
    fn panel_name(&self) -> &'static str {
        "patchwork.chat"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for ChatPanel {
    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}
