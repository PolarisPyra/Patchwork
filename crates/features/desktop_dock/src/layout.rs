//! Each view of the dock drawn: the terminal, the logs or the screen, under a problem when one
//! happened. gpui-kit's dock area draws the tabs, the tools and the edge that resizes it.

// Rust guideline compliant 2026-11-28

use gpui::{AnyElement, Role, Window, div, prelude::*, px};
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, radius_sm, theme};

use super::open_tabs::{Dock, DockTab};

/// The room around the terminal's screen: a little at the top, and a gutter at the left.
const SCREEN_TOP: f32 = 4.;
const SCREEN_LEFT: f32 = 20.;

impl Dock {
    /// The view `tab` shows, as its panel in the dock area draws it.
    pub(crate) fn panel_body(
        &mut self,
        tab: DockTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = *theme(cx);
        if tab == DockTab::Terminal && self.focus_terminal && self.shown().next().is_some() {
            self.focus_terminal = false;
            window.focus(&self.term_focus, cx);
        }
        let body = match tab {
            DockTab::Terminal => {
                let tabs = (self.shown().count() > 1).then(|| self.shell_tabs(cx));
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .children(tabs)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .pt(px(SCREEN_TOP))
                            .pl(px(SCREEN_LEFT))
                            .child(self.terminal_view(window, cx)),
                    )
                    .into_any_element()
            }
            DockTab::Output => div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(self.output_view(window, cx))
                .into_any_element(),
            DockTab::Screen => div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(self.screen_view(window, cx))
                .into_any_element(),
        };
        div()
            .id("panel")
            .role(Role::Region)
            .aria_label("Panel")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(t.bg_editor)
            .child(body)
            // A problem shows over the top of the view, as the web panel's does.
            .children(self.error.clone().map(|e| {
                div()
                    .id("panel-error")
                    .role(Role::Alert)
                    .absolute()
                    .top_1()
                    .left_2()
                    .right_2()
                    .px_2()
                    .py_1()
                    .rounded(px(radius_sm()))
                    .bg(t.danger_soft)
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(fs_sm()))
                    .text_color(t.danger)
                    .child(div().flex_1().min_w_0().child(e))
                    .child(
                        patchwork_design_theme::button("panel-error-dismiss")
                            .ghost()
                            .xsmall()
                            .icon(IconName::X)
                            .accessibility_label("Dismiss")
                            .tooltip("Dismiss")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.error = None;
                                cx.notify();
                            })),
                    )
            }))
            .into_any_element()
    }
}
