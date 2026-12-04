//! The look of a resize divider: a hairline that lights up blue under the pointer.

// Rust guideline compliant 2026-11-29

use std::rc::Rc;
use std::time::Duration;

use gpui::base::{ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, Transition, transition};
use gpui::component::ActiveTheme as _;
use gpui::{AnyElement, App, Axis, Pixels, Window, deferred, div, prelude::*, px};

/// How thick the highlight is across the hairline it covers.
const HIGHLIGHT_THICKNESS: Pixels = px(3.);
/// How long the highlight takes to fade in or out.
const FADE: Duration = Duration::from_millis(120);

/// How strongly the highlight shows in `state`: not at all at rest, fully under the pointer.
///
/// The highlight is the same size in every state and only fades. A divider that changes size
/// while it is dragged animates over the frames that resize the window, which come late and
/// uneven, and it moves in visible steps.
fn highlight(state: ResizeHandleState) -> f32 {
    match state {
        ResizeHandleState::Idle => 0.,
        ResizeHandleState::Hovered | ResizeHandleState::Pressed | ResizeHandleState::Dragging => 1.,
    }
}

/// A resize divider: the theme's hairline, covered by a blue band while it is hovered or dragged.
#[must_use]
pub fn divider() -> ResizeHandleRenderer {
    Rc::new(|handle, window, cx| Some(render(handle, window, cx)))
}

fn render(handle: &ResizeHandleContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let axis = handle.axis();
    // Sampled on every frame, so a fade cut short goes back from where it was.
    let opacity = transition(
        "divider-highlight",
        highlight(handle.state()),
        Transition::new(FADE),
        window,
        cx,
    )
    .clamp(0., 1.);
    let theme = cx.theme();
    div()
        .flex_none()
        .flex()
        .bg(theme.border)
        .map(|line| match axis {
            Axis::Horizontal => line.w(px(1.)).h_full(),
            Axis::Vertical => line.h(px(1.)).w_full(),
        })
        .when(opacity > 0.01, |line| {
            let band = div()
                .flex_none()
                .bg(theme.drag_border)
                .opacity(opacity)
                // The band overhangs the hairline by a pixel on each side, centered on it.
                .map(|band| match axis {
                    Axis::Horizontal => band
                        .h_full()
                        .w(HIGHLIGHT_THICKNESS)
                        .ml((HIGHLIGHT_THICKNESS - px(1.)) * -0.5),
                    Axis::Vertical => band
                        .w_full()
                        .h(HIGHLIGHT_THICKNESS)
                        .mt((HIGHLIGHT_THICKNESS - px(1.)) * -0.5),
                });
            // A handle on a container's edge would have the band's outer pixel clipped, so there
            // it paints after the tree, as the kit's indicator does.
            line.child(match handle.edge() {
                Some(_) => deferred(band).into_any_element(),
                None => band.into_any_element(),
            })
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resting_divider_is_not_highlighted() {
        assert_eq!(highlight(ResizeHandleState::Idle), 0.);
    }

    #[test]
    fn a_divider_under_the_pointer_or_in_a_drag_is_fully_highlighted() {
        for engaged in [
            ResizeHandleState::Hovered,
            ResizeHandleState::Pressed,
            ResizeHandleState::Dragging,
        ] {
            assert_eq!(highlight(engaged), 1.);
        }
    }
}
