use gpui::base::Sheet;
use gpui::{App, ClickEvent, Div, FocusHandle, Window, div, prelude::*};

/// A sheet over the screen: `scrim` behind `surface`, holding `focus`, shut by `on_close`.
pub fn modal_sheet(
    focus: FocusHandle,
    scrim: impl IntoElement,
    surface: impl IntoElement,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> Sheet {
    Sheet::new(cx)
        .focus_handle(focus)
        .overlay(scrim)
        .surface(surface)
        .on_close(on_close)
}

/// The dark layer behind a sheet, at `opacity`.
#[must_use]
pub fn scrim(opacity: f32) -> Div {
    div()
        .absolute()
        .inset_0()
        .bg(gpui::black().opacity(opacity))
}
