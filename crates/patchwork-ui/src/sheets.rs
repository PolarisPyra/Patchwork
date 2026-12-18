use gpui::{Div, div, prelude::*};

/// The dark layer behind a sheet, at `opacity`.
#[must_use]
pub fn scrim(opacity: f32) -> Div {
    div()
        .absolute()
        .inset_0()
        .bg(gpui::black().opacity(opacity))
}
