//! The rows the setup steps share: headings and the choices to tick.

use quilt::Checkbox;
use quilt::{Disableable as _, Sizable as _};
use gpui::{AnyElement, Div, FontWeight, SharedString, div, prelude::*, px};
use patchwork_ui::{fs_lg, fs_md, fs_sm, radius, Theme};

/// A step's small heading.
pub(super) fn heading(text: &'static str) -> Div {
    div()
        .text_size(px(fs_md()))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// A picked setup choice: a plain, slightly lighter fill and a stronger border, no colour.
pub(super) fn picked<E: Styled>(row: E, t: &Theme) -> E {
    row.border_color(t.border_strong)
        .bg(patchwork_ui::mix_oklab(t.text, t.bg_editor, 0.06))
}

/// A row to tick (`AgentRow`, and a provider to import from): a logo tile, a name with a line
/// under it, then `end`'s badges and the tick.
///
/// The row is the kit's [`Checkbox`], drawn as a card with its box at the end. Its owner adds
/// what a tick does with `on_click`. Unless `enabled`, it can't be ticked, and its box is dimmed.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is a separate piece of what it draws"
)]
pub(super) fn choice_row(
    id: SharedString,
    name: &str,
    detail: String,
    logo: AnyElement,
    end: Vec<AnyElement>,
    checked: bool,
    enabled: bool,
    t: &Theme,
) -> Checkbox {
    let hover = t.bg_hover;
    let row = Checkbox::new(id)
        .accessibility_label(SharedString::from(name.to_string()))
        .checked(checked)
        .disabled(!enabled)
        .when(enabled, gpui::Styled::cursor_pointer)
        // The size of the box: 18px, as the row's tick was.
        .large()
        // The kit leads with the box; the row ends with it.
        .flex_row_reverse()
        .w_full()
        .items_center()
        .gap_3()
        .rounded(px(radius()))
        .border_1()
        .p_4()
        .text_color(t.text)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_4()
                .child(
                    div()
                        .size_11()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(radius()))
                        .bg(t.bg_selected_muted)
                        .child(logo),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(fs_lg()))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name.to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(fs_sm()))
                                .text_color(t.text_muted)
                                .child(detail),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_3()
                        .children(end),
                ),
        );
    if checked {
        picked(row, t)
    } else if enabled {
        row.border_color(t.border).hover(move |s| s.bg(hover))
    } else {
        row.border_color(t.border)
    }
}

/// `SharedString` for an element id made of a prefix and a key.
pub(super) fn key_id(prefix: &str, key: impl std::fmt::Debug) -> SharedString {
    SharedString::from(format!("{prefix}-{key:?}"))
}
