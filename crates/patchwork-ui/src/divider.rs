//! Hairline between Quilt panes.
use gpui::{AnyElement, App, Axis, Pixels, div, prelude::*, px};
const HIGHLIGHT_THICKNESS: Pixels = px(3.);

pub fn divider(axis: Axis, active: bool, cx: &App) -> AnyElement {
    let theme = crate::theme(cx);
    div()
        .flex_none()
        .flex()
        .bg(theme.border)
        .map(|line| match axis {
            Axis::Horizontal => line.w(px(1.)).h_full(),
            Axis::Vertical => line.h(px(1.)).w_full(),
        })
        .when(active, |line| {
            let band = div()
                .flex_none()
                .bg(theme.accent)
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
            line.child(band)
        })
        .into_any_element()
}
