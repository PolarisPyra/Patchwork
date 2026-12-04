//! The rows the setup steps share: headings and the choices to tick.

// Rust guideline compliant 2026-11-29

use gpui::component::checkbox::Checkbox;
use gpui::component::{Colorize as _, Disableable as _, Sizable as _};
use gpui::{AnyElement, Div, FontWeight, SharedString, div, prelude::*, px};
use patchwork_design_theme::{fs_lg, fs_md, fs_sm, radius, Theme};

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
        .bg(t.text.mix_oklab(t.bg_editor, 0.06))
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

#[cfg(test)]
mod tests {
    use gpui::test::TestWindowExt as _;
    use gpui::{TestAppContext, Window, div, prelude::*};
    use patchwork_design_theme::Theme;

    use super::choice_row;

    /// Two rows to tick: one that can be, and one that can't.
    struct Rows {
        ticked: bool,
        locked: bool,
    }

    impl Render for Rows {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let t = Theme::dark();
            let row = |id: &'static str, checked, enabled| {
                let logo = div().into_any_element();
                choice_row(
                    id.into(),
                    id,
                    "A line".into(),
                    logo,
                    vec![],
                    checked,
                    enabled,
                    &t,
                )
            };
            div()
                .child(row("free", self.ticked, true).on_click(cx.listener(
                    |rows, on: &bool, _, cx| {
                        rows.ticked = *on;
                        cx.notify();
                    },
                )))
                .child(row("held", self.locked, false).on_click(cx.listener(
                    |rows, on: &bool, _, cx| {
                        rows.locked = *on;
                        cx.notify();
                    },
                )))
        }
    }

    #[gpui::test]
    fn a_row_is_a_named_checkbox_that_a_click_ticks(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
        });
        let (view, cx) = cx.add_window_view(|_, _| Rows {
            ticked: false,
            locked: false,
        });
        cx.update(|window, cx| {
            window.render_frame(cx);
            let free = window.find("free");
            assert_eq!(free.role(), Some(gpui::Role::CheckBox));
            assert_eq!(free.label(), Some("free"));
            assert_eq!(free.checked(), Some(false));
            assert_eq!(window.find("held").disabled(), Some(true));

            window.click("free", cx);
            window.click("held", cx);
            window.render_frame(cx);
            assert_eq!(window.find("free").checked(), Some(true));
            assert!(view.read(cx).ticked);
            assert!(
                !view.read(cx).locked,
                "a row that can't be ticked stays as it is"
            );
        });
    }
}
