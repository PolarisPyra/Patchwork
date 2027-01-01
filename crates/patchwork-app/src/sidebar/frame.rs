//! The sidebar drawn: its sections and their labels.

use gpui::{
    AnyElement, ClickEvent, Div, ExternalPaths, FontWeight, Role, Stateful, div, prelude::*, px,
};
use quilt::Sizable as _;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use quilt::Empty;
use quilt::Kbd;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_md, fs_sm, radius_sm, theme};

use crate::sidebar::archived_list::archived_view;
use crate::sidebar::chat_row::{TREE_ROW_H, TREE_SECTION_H};
use crate::sidebar::task_list::tasks_view;
use crate::sidebar::{Sidebar, SidebarEvent, View};

/// A collapsible sidebar section's heading: a caret toggle, its title, and `action` at the end.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is a separate piece of the heading or its toggle"
)]
pub(super) fn section_heading(
    id: &'static str,
    toggle_id: &'static str,
    section: &'static str,
    label: &str,
    title: &'static str,
    open: bool,
    first: bool,
    action: AnyElement,
    t: &Theme,
    cx: &mut Context<Sidebar>,
) -> Stateful<Div> {
    let collapse = format!("Collapse {label}");
    let expand = format!("Expand {label}");
    div()
        .id(id)
        .role(Role::TreeItem)
        .aria_level(1)
        .aria_label(label.to_string())
        .aria_expanded(open)
        .flex_none()
        .mr(px(-patchwork_ui::roomy(4.)))
        .flex()
        .items_center()
        .justify_between()
        .mt(px(if first { 4. } else { 10. }))
        .h(px(patchwork_ui::roomy(TREE_SECTION_H)))
        .mb_0p5()
        .pl_0p5()
        .pr_2()
        .text_size(px(patchwork_ui::fs_sm()))
        .font_weight(FontWeight::BOLD)
        .text_color(t.text_subtle)
        .cursor_pointer()
        .hover(move |s| s.text_color(t.text))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.toggle_collapsed(section, cx);
        }))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(
                    patchwork_ui::button(toggle_id)
                        .ghost()
                        .small()
                        .w_4()
                        .h_5()
                        .p_0()
                        .flex_none()
                        .icon(if open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretRight
                        })
                        .accessibility_label(if open { collapse } else { expand })
                        .aria_expanded(open)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_collapsed(section, cx);
                        })),
                )
                .child(div().min_w_0().truncate().child(title)),
        )
        .child(action)
}

/// The sidebar showing `view`.
pub(crate) fn render(
    w: &mut Sidebar,
    view: View,
    window: &mut gpui::Window,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let t = *theme(cx);
    let body = match view {
        View::Tasks => tasks_view(w, window, cx).into_any_element(),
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
        // The window gives the sidebar its width and the full height beside the activity bar,
        // and draws the edge that resizes it: the divider of the kit's group it sits in.
        .size_full()
        .min_h_0()
        .bg(t.bg_panel)
        .text_size(px(patchwork_ui::fs_md()))
        // Folders held over the project list light it up; dropped, each becomes a project. A
        // drag holding any file is turned away.
        .when(view == View::Tasks, |s| {
            s.can_drop(|value, _, _| {
                value
                    .downcast_ref::<ExternalPaths>()
                    .is_some_and(|files| files.paths().iter().all(|p| p.is_dir()))
            })
            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(t.bg_hover))
            .on_drop(cx.listener(|_, files: &ExternalPaths, _, cx| {
                cx.emit(SidebarEvent::AddFolders(files.paths().to_vec()));
                cx.stop_propagation();
            }))
        })
        .when(matches!(view, View::Tasks | View::Archived), |s| {
            // Drawn as a field, so it answers as one: hover brightens the text and keeps the
            // fill, with no accent fill and no ring left behind by a click.
            let field = ButtonCustomVariant::new(cx)
                .color(t.border_strong)
                .foreground(t.text_muted)
                .hover_foreground(t.text)
                .hover(t.bg_input)
                .active(t.bg_input);
            s.child(
                div()
                    .mx_2()
                    .mt_3()
                    .mb_0p5()
                    .h_8()
                    .flex_none()
                    .flex()
                    .gap_1()
                    .child(
                        patchwork_ui::button("search")
                            .custom(field)
                            .accessibility_label("Search…")
                            .h_8()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .rounded(px(radius_sm()))
                            .bg(t.bg_input)
                            .px_2()
                            .text_color(t.text_muted)
                            .child(
                                div()
                                    .size_full()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_size(px(fs_md()))
                                    .child(icon(IconName::MagnifyingGlass, 18.).flex_none())
                                    .child(div().min_w_0().truncate().child("Search…"))
                                    .children(
                                        gpui::Keystroke::parse("ctrl-k")
                                            .ok()
                                            .map(|stroke| Kbd::new(stroke).ml_auto().flex_none()),
                                    ),
                            )
                            .on_click(cx.listener(|_, e: &ClickEvent, window, cx| {
                                if !e.is_keyboard() {
                                    window.blur(cx);
                                }
                                cx.emit(SidebarEvent::Search);
                            })),
                    ),
            )
        })
        .child(body)
        // A line sets the sidebar's foot apart from the lists above it, as on the phone: the
        // usage button on the left, the account switcher on the right.
        .child(
            div()
                .flex_none()
                .border_t_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .py_1p5()
                .px_2()
                .children(w.host.usage(window, cx))
                .children(w.host.account_switcher(window, cx)),
        )
}

/// A quiet row in place of an empty list.
///
/// It is the kit's [`Empty`] drawn as one muted line, left-aligned like the rows it stands in for.
pub(crate) fn empty_row(text: &'static str, t: &Theme) -> Empty {
    Empty::new()
        .min_h(px(patchwork_ui::roomy(TREE_ROW_H)))
        .min_w_0()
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

/// A section's label: a quiet heading with its action on the right.
pub(crate) fn section_label(text: &str, first: bool, action: Option<AnyElement>, t: &Theme) -> Div {
    div()
        .flex_none()
        .min_w_0()
        .mr(px(-2.))
        .flex()
        .items_center()
        .justify_between()
        .gap_1()
        .pt(px(if first { 4. } else { 10. }))
        .pl_0p5()
        .text_size(px(fs_sm()))
        .font_weight(FontWeight::BOLD)
        .text_color(t.text_subtle)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(text.to_uppercase()),
        )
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

/// The icon a project, folder or agent leads its row with.
pub(crate) fn group_icon(name: IconName, group: gpui::SharedString, t: &Theme) -> impl IntoElement {
    let text = t.text;
    div()
        .w_4()
        .flex_none()
        .flex()
        .justify_center()
        .mr_1()
        .text_color(t.text_muted)
        .group_hover(group, move |s| s.text_color(text))
        .child(icon(name, 16.))
}

/// The caret at the right of a group's row: down while its rows are listed, right while they
/// are folded away.
pub(crate) fn fold_caret(open: bool, group: gpui::SharedString, t: &Theme) -> impl IntoElement {
    let glyph = if open {
        IconName::CaretDown
    } else {
        IconName::CaretRight
    };
    let text = t.text;
    div()
        .flex_none()
        .mr(px(1.))
        .text_color(t.text_muted)
        .group_hover(group, move |s| s.text_color(text))
        .child(icon(glyph, 14.))
}
