//! The download icon, whose arrow drops into its tray to show a download happened.

// Rust guideline compliant 2026-10-09

use std::f32::consts::PI;
use std::time::{Duration, Instant};

use gpui::{AnyElement, App, IntoElement, Transformation, div, point, prelude::*, px};

use crate::icons::{IconName, icon};

/// How long the arrow takes to drop into the tray and come back.
pub const DOWNLOAD_MOTION: Duration = Duration::from_millis(700);

/// How far through its drop the arrow is, for a download made at `since`.
///
/// `None` once the drop is over, when nothing was downloaded, or with Reduce motion on, so the
/// icon then rests. While this is `Some`, the caller requests animation frames.
#[must_use]
pub fn download_progress(since: Option<Instant>, cx: &App) -> Option<f32> {
    if cx.reduce_motion() {
        return None;
    }
    let p = since?.elapsed().as_secs_f32() / DOWNLOAD_MOTION.as_secs_f32();
    (p < 1.).then_some(p)
}

/// The download icon, `size` square, its arrow `progress` through its drop.
///
/// At rest (`None`) it is the plain [`IconName::DownloadSimple`]. Moving, the arrow drops into
/// the tray and fades, the tray gives a little under it, and the arrow comes back from above.
#[must_use]
pub fn download_icon(size: f32, progress: Option<f32>) -> AnyElement {
    let Some(p) = progress else {
        return icon(IconName::DownloadSimple, size).into_any_element();
    };
    // The drawing is on a 256 grid.
    let unit = size / 256.;
    let shift = |dy: f32| Transformation::default().with_translation(point(px(0.), px(dy * unit)));
    let arrow = if p < 0.45 {
        let x = ease_in(p / 0.45);
        shift(44. * x).with_alpha(1. - x)
    } else {
        let x = ease_out((p - 0.45) / 0.55);
        shift(-44. * (1. - x)).with_alpha(x)
    };
    let give = (PI * span(p, 0.3, 0.6)).sin();
    let part = |path: &'static str, moved: Transformation| {
        gpui::component::Icon::empty()
            .path(path)
            .absolute()
            .top_0()
            .left_0()
            .size(px(size))
            .transform(moved)
    };
    div()
        .relative()
        .flex_none()
        .size(px(size))
        .child(part("icons/download-simple-tray.svg", shift(10. * give)))
        .child(part("icons/download-simple-arrow.svg", arrow))
        .into_any_element()
}

fn span(p: f32, a: f32, b: f32) -> f32 {
    ((p - a) / (b - a)).clamp(0., 1.)
}

fn ease_in(x: f32) -> f32 {
    x.powi(3)
}

fn ease_out(x: f32) -> f32 {
    1. - (1. - x).powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eases_run_from_rest_to_rest() {
        assert!(ease_in(0.).abs() < f32::EPSILON && (ease_in(1.) - 1.).abs() < f32::EPSILON);
        assert!(ease_out(0.).abs() < f32::EPSILON && (ease_out(1.) - 1.).abs() < f32::EPSILON);
        assert!(span(0.1, 0.3, 0.6).abs() < f32::EPSILON);
        assert!((span(0.9, 0.3, 0.6) - 1.).abs() < f32::EPSILON);
    }
}
