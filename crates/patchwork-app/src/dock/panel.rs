//! The dock header and the active view. The workspace owns the surrounding split.
use gpui::{prelude::*, Window, div};
use quilt::{
    tab::{TabBar, tab},
    button::ButtonVariants as _,
    Sizable as _,
};
use patchwork_ui::{button, icons::IconName, theme};
use super::{Dock, DockEvent, tabs::VIEW_TABS};
impl Render for Dock {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let active = VIEW_TABS
            .iter()
            .position(|(key, _)| *key == self.tab)
            .unwrap_or_default();
        let tools = quilt::h_flex()
            .min_w_0()
            .overflow_hidden()
            .children(self.header_tools(cx))
            .child(
                button("zoom-dock")
                    .small()
                    .ghost()
                    .accessibility_label(if self.zoomed {
                        "Restore panel"
                    } else {
                        "Maximize panel"
                    })
                    .icon(if self.zoomed {
                        IconName::ArrowsInSimple
                    } else {
                        IconName::ArrowsOutSimple
                    })
                    .on_click(cx.listener(|dock, _, _, cx| {
                        dock.zoomed = !dock.zoomed;
                        cx.notify();
                    })),
            )
            .child(
                button("close-dock")
                    .small()
                    .ghost()
                    .accessibility_label("Close panel")
                    .icon(IconName::X)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DockEvent::Close))),
            );
        let tabs = TabBar::new("dock-views")
            .children(
                VIEW_TABS
                    .iter()
                    .enumerate()
                    .map(|(i, (_, name))| tab(i).child(*name)),
            )
            .selected_index(active)
            .suffix(tools)
            .on_click(cx.listener(|dock, i: &usize, window, cx| {
                let key = VIEW_TABS[*i].0;
                if key != dock.tab {
                    dock.show(key, cx);
                }
                if *i == 0 {
                    window.focus(&dock.term_focus, cx);
                } else {
                    window.focus(&dock.focus, cx);
                }
            }));
        quilt::v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(t.bg_panel)
            .child(tabs)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.panel_body(self.tab, window, cx)),
            )
    }
}
