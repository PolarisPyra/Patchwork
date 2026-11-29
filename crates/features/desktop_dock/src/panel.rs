//! The dock's views as gpui-kit dock panels: one each for the terminal, the logs and the screen,
//! all drawing from the one [`Dock`] that runs them.
//!
//! Selecting a panel's tab, or opening the dock area's bottom dock, shows that view in the
//! [`Dock`]; the workspace hides the dock when the bottom dock closes.

// Rust guideline compliant 2026-11-28

use gpui::component::dock::{BasePanel, Panel, PanelControl, PanelEvent};
use gpui::{
    AnyElement, App, Entity, EventEmitter, FocusHandle, Focusable, SharedString, Subscription,
    Window, div, prelude::*,
};

use crate::open_tabs::{Dock, DockTab};
use crate::tabs::view_tabs;

/// One of the dock's views in gpui-kit's dock area.
pub struct DockPanel {
    dock: Entity<Dock>,
    tab: DockTab,
    _redraw: Subscription,
}

impl std::fmt::Debug for DockPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DockPanel")
            .field("tab", &self.tab)
            .finish_non_exhaustive()
    }
}

impl DockPanel {
    /// The panels for each of `dock`'s views, in the order their tabs are drawn.
    pub fn for_each_view(dock: &Entity<Dock>, cx: &mut App) -> [Entity<Self>; 3] {
        [DockTab::Terminal, DockTab::Output, DockTab::Screen].map(|tab| {
            let dock = dock.clone();
            cx.new(|cx| Self {
                _redraw: cx.observe(&dock, |_, _, cx| cx.notify()),
                dock,
                tab,
            })
        })
    }

    /// The view this panel shows.
    #[must_use]
    pub fn tab(&self) -> DockTab {
        self.tab
    }
}

/// The name a view's tab shows.
fn label(tab: DockTab) -> &'static str {
    view_tabs(true)
        .iter()
        .find_map(|(t, label)| (*t == tab).then_some(*label))
        .unwrap_or("Panel")
}

impl EventEmitter<PanelEvent> for DockPanel {}

impl Focusable for DockPanel {
    /// The terminal takes the keys when its tab is picked; the other views take them on the
    /// panel.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        let dock = self.dock.read(cx);
        match self.tab {
            DockTab::Terminal => dock.term_focus.clone(),
            DockTab::Output | DockTab::Screen => dock.focus.clone(),
        }
    }
}

impl Render for DockPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.tab;
        self.dock
            .update(cx, |dock, cx| dock.panel_body(tab, window, cx))
    }
}

impl BasePanel for DockPanel {
    fn panel_name(&self) -> &'static str {
        match self.tab {
            DockTab::Terminal => "patchwork.dock.terminal",
            DockTab::Output => "patchwork.dock.output",
            DockTab::Screen => "patchwork.dock.screen",
        }
    }

    /// The Screen view is there only while an agent uses the computer.
    fn visible(&self, cx: &App) -> bool {
        self.tab != DockTab::Screen || self.dock.read(cx).computer_use
    }

    /// The views stay; the dock closes as a whole.
    fn closable(&self, _: &App) -> bool {
        false
    }

    /// A picked tab shows its view. Closing the dock hides it, which the workspace hears from
    /// the dock area, so a tab losing its place to another hides nothing.
    fn set_active(&mut self, active: bool, _: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab;
        self.dock.update(cx, |dock, cx| {
            if active && !(dock.visible && dock.tab == tab) {
                dock.show(tab, cx);
            }
        });
    }
}

impl Panel for DockPanel {
    fn tab_name(&self, _: &App) -> Option<SharedString> {
        Some(label(self.tab).into())
    }

    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        label(self.tab)
    }

    /// The view's own tools: the terminal chooser and new terminal, or the log and its level.
    fn title_suffix(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let tools: Vec<AnyElement> = self.dock.update(cx, Dock::header_tools);
        (!tools.is_empty()).then(|| div().flex().items_center().gap_0p5().children(tools))
    }

    fn zoom_control(&self, _: &App) -> Option<PanelControl> {
        Some(PanelControl::Both)
    }

    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_view_has_its_tab_name() {
        assert_eq!(label(DockTab::Terminal), "Terminal");
        assert_eq!(label(DockTab::Output), "Output");
        assert_eq!(label(DockTab::Screen), "Screen");
    }
}
