//! The sidebar drawn: its sections and their labels.

// Rust guideline compliant 2026-11-28

use gpui::{
    AnyElement, Axis, Div, ExternalPaths, MouseButton, MouseDownEvent, Role, div, prelude::*, px,
};
use gpui::component::button::ButtonVariants as _;
use gpui::component::empty::Empty;
use gpui::component::kbd::Kbd;
use gpui::component::resizable::{HandleEdge, resize_handle};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, radius_sm, theme};

use crate::archived_list::archived_view;
use crate::task_list::tasks_view;
use crate::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH, Sidebar, SidebarEvent, View};

/// The sidebar showing `view`.
pub(crate) fn render(
    w: &mut Sidebar,
    view: View,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let t = *theme(cx);
    let width = w.host.width(cx);
    let body = match view {
        View::Tasks => tasks_view(w, cx).into_any_element(),
        View::Archived => archived_view(w, cx).into_any_element(),
        View::Changes => div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(w.host.changes(cx))
            .into_any_element(),
    };
    div()
        .id("sidebar")
        .role(Role::Complementary)
        .aria_label("Sidebar")
        .relative()
        .flex()
        .flex_col()
        // The window gives the sidebar its width and the full height beside the activity bar.
        .size_full()
        .min_h_0()
        .border_r_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .text_size(px(patchwork_design_theme::fs_md()))
        // Folders held over the project list light it up; dropped, each becomes a project. A
        // drag holding any file is turned away.
        .when(view == View::Tasks, |s| {
            s.can_drop(|value, _, _| {
                value
                    .downcast_ref::<ExternalPaths>()
                    .is_some_and(|files| files.paths().iter().all(|p| p.is_dir()))
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(t.bg_hover))
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                this.add_dropped_folders(files.paths(), cx);
                cx.stop_propagation();
            }))
        })
        .child(
            resize_handle::<(), gpui::Empty>("sidebar-resize", Axis::Horizontal)
                .inside(HandleEdge::Trailing)
                .role(Role::Splitter)
                .aria_orientation(gpui::Orientation::Vertical)
                .aria_label("Resize sidebar")
                .aria_numeric_value(f64::from(width))
                .aria_min_numeric_value(f64::from(SIDEBAR_MIN))
                .aria_max_numeric_value(f64::from(SIDEBAR_MAX))
                .tab_index(0)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, e: &MouseDownEvent, _, cx| {
                        cx.emit(SidebarEvent::StartResize(f32::from(e.position.x)));
                        cx.stop_propagation();
                    }),
                )
                .on_key_down(cx.listener(|this, e: &gpui::KeyDownEvent, _, cx| {
                    let step = match e.keystroke.key.as_str() {
                        "left" => -16.,
                        "right" => 16.,
                        _ => return,
                    };
                    let width = (this.host.width(cx) + step).clamp(SIDEBAR_MIN, SIDEBAR_MAX);
                    cx.emit(SidebarEvent::SetWidth(width));
                }))
                .on_click(cx.listener(|_, e: &gpui::ClickEvent, _, cx| {
                    if e.click_count() == 2 {
                        cx.emit(SidebarEvent::SetWidth(SIDEBAR_WIDTH));
                    }
                })),
        )
        .when(matches!(view, View::Tasks | View::Archived), |s| {
            s.child(
                patchwork_design_theme::button("search")
                    .ghost()
                    .accessibility_label("Search…")
                    .mx_2()
                    .mt_3()
                    .mb_0p5()
                    .h_8()
                    .flex_none()
                    .rounded(px(radius_sm()))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg_input)
                    .px_2()
                    .text_color(t.text_muted)
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(fs_md()))
                            .child(icon(IconName::MagnifyingGlass, 18.))
                            .child("Search…")
                            .children(
                                gpui::Keystroke::parse("ctrl-k")
                                    .ok()
                                    .map(|stroke| Kbd::new(stroke).ml_auto()),
                            ),
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SidebarEvent::Search))),
            )
        })
        .child(body)
        .children(w.host.usage(cx))
}

/// A quiet row in place of an empty list.
///
/// It is the kit's [`Empty`] drawn as one muted line, left-aligned like the rows it stands in for.
pub(crate) fn empty_row(text: &'static str, t: &Theme) -> Empty {
    Empty::new()
        .h(px(patchwork_design_theme::roomy(28.)))
        .flex_none()
        .items_start()
        .gap_0()
        .p_0()
        .px_1p5()
        .rounded_none()
        .text_left()
        .text_size(px(fs_md()))
        .text_color(t.text_muted)
        .child(text)
}

/// A section's label: a small uppercase heading with its action on the right.
pub(crate) fn section_label(text: &str, first: bool, action: Option<AnyElement>, t: &Theme) -> Div {
    div()
        .flex_none()
        .mr(px(-2.))
        .flex()
        .items_center()
        .justify_between()
        .pt(px(if first { 4. } else { 10. }))
        .pl_1p5()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .child(div().child(text.to_uppercase()))
        .children(action)
}

/// The chevron of a project or folder, pointing right while it is closed.
pub(crate) fn twistie(open: bool) -> impl IntoElement {
    div()
        .w_4()
        .flex_none()
        .flex()
        .justify_center()
        .ml(px(3.))
        .mr(px(3.))
        .child(icon(
            if open {
                IconName::Twistie
            } else {
                IconName::TwistieClosed
            },
            16.,
        ))
}
