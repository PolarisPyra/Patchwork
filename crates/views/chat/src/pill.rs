//! The glass pill a message is written in, shared by the chat's composer and the Orchestrator
//! page: its frame, its round send button, and the chips under it.

// Rust guideline compliant 2026-10-09

use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::{
    App, BoxShadow, Div, ElementId, FontWeight, Hsla, SharedString, Stateful, div, point,
    prelude::*, px,
};

use patchwork_design_theme::fs_sm;

/// The send button's size.
pub const SEND: f32 = 36.;

/// The space between the send button and the pill's edge.
pub const PILL_PAD: f32 = 8.;

/// How round the pill's corners are: half its height while it holds one line, so a one-line pill
/// is round at the ends and a taller one keeps the same corners.
pub const PILL_RADIUS: f32 = SEND / 2. + PILL_PAD;

/// The pill's frame: its corners, its border, its glass and the shadow under it, `0 4px 14px`:
/// short enough to lift the pill off the page without a glow round its edge.
pub fn pill(id: impl Into<ElementId>, border: Hsla, glass: Hsla, shadow: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .rounded(px(PILL_RADIUS))
        .border_1()
        .border_color(border)
        .bg(glass)
        .shadow(vec![BoxShadow {
            color: shadow,
            offset: point(px(0.), px(4.)),
            blur_radius: px(14.),
            spread_radius: px(0.),
            inset: false,
        }])
}

/// The round button at the pill's end, in the text's color with the glass's color on it, or
/// faint while there is nothing to send. Its corners are the caller's, as a split button rounds
/// only one side.
pub fn send_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    ready: bool,
    ink: Hsla,
    paper: Hsla,
    cx: &App,
) -> Button {
    let (fill, hover) = if ready {
        (ink.opacity(0.92), ink.opacity(0.8))
    } else {
        (ink.opacity(0.14), ink.opacity(0.14))
    };
    let fg = if ready { paper } else { ink.opacity(0.5) };
    let label: SharedString = label.into();
    patchwork_design_theme::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(fg)
                .hover(hover)
                .active(hover),
        )
        .accessibility_label(label.clone())
        .tooltip(label)
        .size(px(SEND))
        .rounded(px(0.))
        .px_0()
        .flex_none()
        .bg(fill)
        .text_color(fg)
}

/// A chip under the pill that opens a menu, holding `row`, its text faint until hovered. A press
/// on it leaves the keys in the field, where they go back once a pick is made.
pub fn pill_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    row: Div,
    ink: Hsla,
    cx: &App,
) -> Button {
    let shade = ink.opacity(0.08);
    patchwork_design_theme::button(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .foreground(ink)
                .hover(shade)
                .active(shade),
        )
        .accessibility_label(label)
        .h_7()
        .px_2p5()
        .rounded_full()
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink.opacity(0.7))
        .child(row.flex().items_center().gap_1p5().text_size(px(fs_sm())))
}
