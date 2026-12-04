//! The glass pill a message is written in, shared by the chat's composer and the Orchestrator
//! page: its frame, its round send button, and the chips under it.

// Rust guideline compliant 2026-10-09

use gpui::{BoxShadow, Div, ElementId, Hsla, Stateful, div, point, prelude::*, px};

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
