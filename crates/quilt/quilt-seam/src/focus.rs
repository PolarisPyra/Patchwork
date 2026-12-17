//! Showing keyboard focus on a control, as CSS `:focus-visible` decides it.

use gpui::{Div, FocusHandle, Hsla, Pixels, StyleRefinement, Window, div, prelude::*, px};

/// How wide the focus ring is, outside the control's edge.
pub const FOCUS_RING_WIDTH: Pixels = px(3.);
/// How strongly the focus ring is inked, of the focus color.
pub const FOCUS_RING_OPACITY: f32 = 0.5;

/// Whether a control that acts on a click should show that `focus` holds focus: only when the
/// last input was the keyboard, so a click or a dialog's initial focus draws no ring.
#[must_use]
pub fn is_focus_visible(focus: &FocusHandle, window: &Window) -> bool {
    focus.is_focused(window) && window.last_input_was_keyboard()
}

/// The width `style` gives the control's top border.
#[must_use]
pub fn border_width(style: &StyleRefinement, window: &Window) -> Pixels {
    style
        .border_widths
        .top
        .map_or(Pixels::ZERO, |width| width.to_pixels(window.rem_size()))
}

/// The corner radius `style` gives the control's top-left corner.
#[must_use]
pub fn corner_of(style: &StyleRefinement, window: &Window) -> Pixels {
    style
        .corner_radii
        .top_left
        .map_or(Pixels::ZERO, |radius| radius.to_pixels(window.rem_size()))
}

/// The focus ring of a control with corners of `corner` and a border `border` wide: a band
/// [`FOCUS_RING_WIDTH`] wide just outside its edge, in `ring` at [`FOCUS_RING_OPACITY`].
#[must_use]
pub fn focus_ring(corner: Pixels, border: Pixels, ring: Hsla) -> Div {
    let out = -(FOCUS_RING_WIDTH + border);
    div()
        .flex_none()
        .absolute()
        .top(out)
        .left(out)
        .right(out)
        .bottom(out)
        .rounded(corner + FOCUS_RING_WIDTH)
        .border(FOCUS_RING_WIDTH)
        .border_color(ring.opacity(FOCUS_RING_OPACITY))
}
