pub(crate) mod component_theme;

use gpui::{App, WindowAppearance};
use patchwork_domain::themes::{Applied, Paint};

/// Draws the app in what the appearance settings came to, as `quilt_swatch::apply` does, and
/// mirrors the result into gpui-component's theme for the components it still draws.
pub fn apply(applied: Applied, appearance: WindowAppearance, cx: &mut App) {
    quilt_swatch::apply(applied, appearance, cx);
    let blink = !quilt_swatch::applied(cx).steady_cursor;
    let theme = *quilt_swatch::theme(cx);
    component_theme::mirror(&theme, blink, cx);
}

/// Draws the app for a new appearance of the system, from the settings last applied.
pub fn follow(appearance: WindowAppearance, cx: &mut App) {
    let look = quilt_swatch::applied(cx);
    if matches!(look.paint, Paint::System { .. }) {
        apply(Applied::clone(&look), appearance, cx);
        cx.refresh_windows();
    }
}
