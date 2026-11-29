//! The dock's height as the user left it, kept between launches. gpui-kit's dock area holds the
//! height while the app runs, clamps it to the window and drags it by its edge.

// Rust guideline compliant 2026-11-28

use patchwork_client::local::core::Core;

/// The dock's height before the user has changed it.
pub const PANEL_DEFAULT: f32 = 260.;
const PANEL_HEIGHT_KEY: &str = "patchwork-panel-height";

/// The dock's height as the user last left it.
#[must_use]
pub fn kept_height(core: &Core) -> f32 {
    parse_height(core.state(PANEL_HEIGHT_KEY).as_deref())
}

/// Keeps `height` as the dock's height for the next launch.
pub fn keep_height(core: &Core, height: f32) {
    if let Err(e) = core.set_state(PANEL_HEIGHT_KEY, &height.round().to_string()) {
        log::warn!(error:% = e; "could not keep the panel's height: {{error}}");
    }
}

/// The height a kept value gives: the usual one when nothing, or nothing usable, was kept.
fn parse_height(kept: Option<&str>) -> f32 {
    kept.and_then(|h| h.parse::<f32>().ok())
        .filter(|h| h.is_finite() && *h > 0.)
        .unwrap_or(PANEL_DEFAULT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_height_comes_back() {
        assert_eq!(parse_height(Some("340")), 340.);
    }

    #[test]
    fn nothing_usable_kept_gives_the_usual_height() {
        assert_eq!(parse_height(None), PANEL_DEFAULT);
        assert_eq!(parse_height(Some("tall")), PANEL_DEFAULT);
        assert_eq!(parse_height(Some("-5")), PANEL_DEFAULT);
        assert_eq!(parse_height(Some("NaN")), PANEL_DEFAULT);
    }
}
