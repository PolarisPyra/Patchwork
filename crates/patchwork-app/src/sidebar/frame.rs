//! The sidebar drawn: its sections and their labels.

use gpui::{AnyElement, ClickEvent, Div, ExternalPaths, FontWeight, Role, div, prelude::*, px};
use gpui::component::Colorize as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui::component::Sizable as _;
use gpui::component::empty::Empty;
use gpui::component::kbd::Kbd;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_md, fs_sm, radius_sm, theme};

use crate::sidebar::archived_list::archived_view;
use crate::sidebar::task_list::tasks_view;
use crate::sidebar::{Sidebar, SidebarEvent, View};

/// The sidebar showing `view`.
pub(crate) fn render(
    w: &mut Sidebar,
    view: View,
    cx: &mut Context<Sidebar>,
) -> impl IntoElement + use<> {
    let t = *theme(cx);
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
            .on_drop(cx.listener(|this, files: &ExternalPaths, _, cx| {
                this.add_dropped_folders(files.paths(), cx);
                cx.stop_propagation();
            }))
        })
        .when(matches!(view, View::Tasks | View::Archived), |s| {
            // Drawn as a field, so it answers as one: hover and press lift the fill a step and
            // firm up the edge, with no accent fill and no ring left behind by a click.
            let field = ButtonCustomVariant::new(cx)
                .color(t.border_strong)
                .foreground(t.text_muted)
                .hover(t.bg_hover.mix_oklab(t.bg_input, 0.35))
                .active(t.bg_hover.mix_oklab(t.bg_input, 0.6));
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
                            .rounded(px(radius_sm()))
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
                            .on_click(cx.listener(|_, e: &ClickEvent, window, cx| {
                                if !e.is_keyboard() {
                                    window.blur(cx);
                                }
                                cx.emit(SidebarEvent::Search);
                            })),
                    )
                    .when(view == View::Tasks, |row| {
                        row.child(
                            patchwork_ui::button("needs-attention")
                                .ghost()
                                .small()
                                .icon(IconName::Bell)
                                .accessibility_label(if w.attention_only {
                                    "Show all chats"
                                } else {
                                    "Show chats needing attention only"
                                })
                                .tooltip(if w.attention_only {
                                    "Show all chats"
                                } else {
                                    "Needs attention"
                                })
                                .size_8()
                                .mr(px(-patchwork_ui::roomy(2.)))
                                .when(w.attention_only, |b| b.text_color(t.warning))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.attention_only = !this.attention_only;
                                    cx.notify();
                                })),
                        )
                    }),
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
        .h(px(patchwork_ui::roomy(28.)))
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
        .mr(px(-2.))
        .flex()
        .items_center()
        .justify_between()
        .pt(px(if first { 4. } else { 10. }))
        .pl_0p5()
        .text_size(px(fs_sm()))
        .font_weight(FontWeight::BOLD)
        .text_color(t.text_subtle)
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

/// The icon a project, folder or agent leads its row with.
pub(crate) fn group_icon(name: IconName, lit: bool, t: &Theme) -> impl IntoElement {
    div()
        .w_4()
        .flex_none()
        .flex()
        .justify_center()
        .ml(px(3.))
        .mr(px(3.))
        .text_color(if lit { t.text } else { t.text_muted })
        .child(icon(name, 16.))
}

/// The caret at the right of a group's row: down while its rows are listed, right while they
/// are folded away.
pub(crate) fn fold_caret(open: bool, lit: bool, t: &Theme) -> impl IntoElement {
    let glyph = if open {
        IconName::CaretDown
    } else {
        IconName::CaretRight
    };
    div()
        .flex_none()
        .mr(px(1.))
        .child(icon(glyph, 14.).text_color(if lit { t.text } else { t.text_muted }))
}
