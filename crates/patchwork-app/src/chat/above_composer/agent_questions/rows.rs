use gpui::{Div, FontWeight, SharedString, Stateful, div, prelude::*, px};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, font_mono, fs_md, fs_sm, fs_xs};

use super::ROW_RADIUS;
use super::parse::ParsedOption;

pub(super) fn choice_row(
    id: SharedString,
    indicator: Div,
    body: Div,
    shortcut: Div,
    is_selected: bool,
    is_focused: bool,
    t: &Theme,
) -> Stateful<Div> {
    let hover_bg = t.bg_hover;
    let active_bg = t.bg_selected_muted;
    let bg = if is_selected {
        t.bg_accent_soft
    } else if is_focused {
        t.bg_hover
    } else {
        gpui::transparent_black()
    };
    div()
        .id(id)
        .w_full()
        .min_w_0()
        .cursor_pointer()
        .flex()
        .items_center()
        .min_h(px(36.))
        .px(px(8.))
        .py(px(8.))
        .gap_3()
        .rounded(px(ROW_RADIUS))
        .bg(bg)
        .when(!is_selected, |row| {
            row.hover(move |s| s.bg(hover_bg))
                .active(move |s| s.bg(active_bg))
        })
        .child(indicator)
        .child(div().flex_1().min_w_0().child(body))
        .child(shortcut.flex_none())
}

pub(super) fn option_indicator(checked: bool, multi_select: bool, t: &Theme) -> Div {
    let base = div()
        .size(px(15.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(if checked { t.accent } else { t.border_strong })
        .bg(if checked {
            t.accent
        } else {
            gpui::transparent_black()
        });
    if multi_select {
        base.rounded(px(4.)).when(checked, |b| {
            b.child(icon(IconName::Check, 11.).text_color(t.text_on_accent))
        })
    } else {
        base.rounded_full().when(checked, |b| {
            b.child(div().size(px(5.)).rounded_full().bg(t.text_on_accent))
        })
    }
}

pub(super) fn option_body(parsed: ParsedOption, t: &Theme) -> Div {
    let title_row = div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .max_w_full()
                .text_size(px(fs_md()))
                .line_height(px(20.))
                .text_color(t.text)
                .child(parsed.title),
        )
        .when(parsed.recommended, |row| {
            row.child(
                div()
                    .flex_none()
                    .text_size(px(fs_xs()))
                    .line_height(px(15.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(t.accent_text)
                    .child("Recommended"),
            )
        });
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(title_row)
        .when_some(parsed.description, |col, desc| {
            col.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(px(fs_sm()))
                    .line_height(px(17.))
                    .text_color(t.text_muted)
                    .child(desc),
            )
        })
}

pub(super) fn row_shortcut(label: String, show_confirm: bool, t: &Theme) -> Div {
    if show_confirm {
        div()
            .h(px(20.))
            .px_2()
            .rounded(px(5.))
            .border_1()
            .border_color(t.accent.opacity(0.45))
            .bg(t.bg_accent_soft)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(fs_xs()))
            .font_weight(FontWeight::BOLD)
            .text_color(t.accent_text)
            .child("↵ Enter")
    } else {
        div()
            .min_w(px(20.))
            .h(px(20.))
            .px_1p5()
            .rounded(px(5.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.bg_editor)
            .flex()
            .items_center()
            .justify_center()
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .font_weight(FontWeight::BOLD)
            .text_color(t.text_muted)
            .child(label)
    }
}
