//! The details beside the chat: the agent's details while they are shown, then the file panel,
//! the Android panel or a quilt. They are the right dock of the chat's gpui-kit dock area, which
//! resizes them by their edge; the dock opens while there is something to show.

// Rust guideline compliant 2026-11-28

use gpui::component::dock::{BasePanel, Panel, PanelControl, PanelEvent};
use gpui::{AnyView, App, EventEmitter, FocusHandle, Focusable, Window, div, prelude::*};
use patchwork_design_theme::theme;

use crate::window::Workspace;

/// The details beside the chat, drawn in the dock area's right dock. The views in it belong to
/// the workspace, which hands them over as they change.
pub(crate) struct DetailsPanel {
    agent: Option<AnyView>,
    content: Option<AnyView>,
    focus: FocusHandle,
}

impl DetailsPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            agent: None,
            content: None,
            focus: cx.focus_handle(),
        }
    }

    /// Shows `agent`'s details and `content` beside the chat, redrawing only when either changed.
    fn show(&mut self, agent: Option<AnyView>, content: Option<AnyView>, cx: &mut Context<Self>) {
        let id = |v: &Option<AnyView>| v.as_ref().map(AnyView::entity_id);
        if id(&agent) == id(&self.agent) && id(&content) == id(&self.content) {
            return;
        }
        self.agent = agent;
        self.content = content;
        cx.notify();
    }

    /// Whether there is anything to show.
    fn is_empty(&self) -> bool {
        self.agent.is_none() && self.content.is_none()
    }
}

impl EventEmitter<PanelEvent> for DetailsPanel {}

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
            .children(self.agent.clone())
            .children(
                self.content
                    .clone()
                    .map(|content| div().flex().flex_1().min_w_0().min_h_0().child(content)),
            )
    }
}

impl BasePanel for DetailsPanel {
    fn panel_name(&self) -> &'static str {
        "patchwork.details"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Panel for DetailsPanel {
    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        None
    }

    /// Each view in it draws its own header.
    fn title_bar(&self, _: &App) -> bool {
        false
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

impl Workspace {
    /// Hands the details panel what shows beside the chat now, and opens the right dock while
    /// there is something to show and closes it when there is not.
    pub(super) fn sync_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agent = self.agent_details_view(window, cx);
        let content = self.canvas_area(cx);
        let details = self.chat_dock.details.clone();
        details.update(cx, |d, cx| d.show(agent, content, cx));
        let wanted = !details.read(cx).is_empty();
        self.show_details_dock(wanted, window, cx);
    }
}
