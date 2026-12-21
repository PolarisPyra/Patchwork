//! How a dialog comes in and goes out, and where it sits in the window: no drawing.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::time::Duration;

use gpui::{Anchor, Pixels, Size, px};

/// How long a dialog takes to slide down into place, and back out.
pub const DIALOG_SLIDE: Duration = Duration::from_millis(250);
/// How long a dialog takes to fade in, and back out.
pub const DIALOG_FADE: Duration = Duration::from_millis(180);
/// The room a dialog keeps from the window's edges.
pub const DIALOG_MARGIN: Pixels = px(16.);
/// How much lower each dialog over another sits, so the one beneath still shows.
pub const DIALOG_STACK_STEP: Pixels = px(16.);

/// How a dialog comes in, and leaves the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialogEntrance {
    /// It fades in while sliding down from the top of the window.
    #[default]
    SlideDown,
    /// It fades in where it stands.
    Fade,
    /// It shows and hides at once.
    None,
}

impl DialogEntrance {
    /// How long the entrance, or the exit, runs: nothing when motion is reduced.
    #[must_use]
    pub fn duration(self, reduce_motion: bool) -> Duration {
        match self {
            _ if reduce_motion => Duration::ZERO,
            Self::SlideDown => DIALOG_SLIDE,
            Self::Fade => DIALOG_FADE,
            Self::None => Duration::ZERO,
        }
    }

    /// The eased share of the way in, from `progress` in `0..=1` of the duration.
    #[must_use]
    pub fn ease(self, progress: f32) -> f32 {
        match self {
            Self::SlideDown => cubic_bezier(1. / 3., 0.72, 2. / 3., 1.)(progress),
            // The kit's `easing_enter` motion token.
            Self::Fade | Self::None => cubic_bezier(0.16, 1., 0.3, 1.)(progress),
        }
    }

    /// How far in a dialog is `elapsed` after it began to come in, and whether it has arrived.
    #[must_use]
    pub fn entering(self, elapsed: Duration, reduce_motion: bool) -> (f32, bool) {
        let duration = self.duration(reduce_motion);
        if elapsed >= duration {
            return (1., true);
        }
        (
            self.ease(elapsed.as_secs_f32() / duration.as_secs_f32()),
            false,
        )
    }

    /// How far in a dialog still is `elapsed` after it began to leave from `from`, and whether
    /// it has gone.
    ///
    /// A dialog closed while still coming in turns back from where it was, over the share of the
    /// duration it had covered, on the same curve.
    #[must_use]
    pub fn leaving(self, from: f32, elapsed: Duration, reduce_motion: bool) -> (f32, bool) {
        let from = from.clamp(0., 1.);
        let duration = self.duration(reduce_motion).mul_f32(from);
        if elapsed >= duration {
            return (0., true);
        }
        let progress = elapsed.as_secs_f32() / duration.as_secs_f32();
        (from * (1. - self.ease(progress)), false)
    }
}

/// A cubic Bézier easing curve, as CSS `cubic-bezier()`, with its output kept in `0..=1`.
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 {
    // The polynomial form of the unit curve, from (0, 0) to (1, 1).
    let (cx, cy) = (3. * x1, 3. * y1);
    let (bx, by) = (3. * (x2 - x1) - cx, 3. * (y2 - y1) - cy);
    let (ax, ay) = (1. - cx - bx, 1. - cy - by);
    let sample_x = move |s: f32| ((ax * s + bx) * s + cx) * s;
    let sample_y = move |s: f32| ((ay * s + by) * s + cy) * s;
    let slope_x = move |s: f32| (3. * ax * s + 2. * bx) * s + cx;

    // Solves x(s) = t for the curve's parameter s: Newton's method, then bisection.
    let solve = move |t: f32| {
        let mut s = t;
        for _ in 0..8 {
            let error = sample_x(s) - t;
            if error.abs() < 1e-6 {
                return s;
            }
            let slope = slope_x(s);
            if slope.abs() < 1e-6 {
                break;
            }
            s = (s - error / slope).clamp(0., 1.);
        }
        let (mut low, mut high) = (0., 1.);
        let mut s = t;
        for _ in 0..32 {
            let x = sample_x(s);
            if (x - t).abs() < 1e-6 {
                break;
            }
            if x < t {
                low = s;
            } else {
                high = s;
            }
            s = f32::midpoint(low, high);
        }
        s
    };

    move |t: f32| {
        let t = t.clamp(0., 1.);
        // The ends exactly, which the polynomial misses by a rounding error.
        if t <= 0. {
            return 0.;
        }
        if t >= 1. {
            return 1.;
        }
        sample_y(solve(t)).clamp(0., 1.)
    }
}

/// What a dialog asks of its place in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialogPlacement {
    /// The width asked for.
    pub width: Pixels,
    /// The most width it may take, below `width`.
    pub max_width: Option<Pixels>,
    /// The gap above it; a tenth of the window's height when not given.
    pub margin_top: Option<Pixels>,
    /// Whether it sits in the middle of the window's height, rather than near the top.
    pub centered: bool,
    /// How many open dialogs are beneath it.
    pub depth: usize,
}

/// Where a dialog goes in a window of `view` size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DialogFrame {
    /// The dialog's corner, or edge, that is put at `x`, `y`.
    pub anchor: Anchor,
    /// The left edge.
    pub x: Pixels,
    /// The top, or the middle when centered.
    pub y: Pixels,
    /// The width it is drawn at.
    pub width: Pixels,
    /// The most height it may take.
    pub max_height: Pixels,
}

impl DialogPlacement {
    /// Where the dialog goes in a window of `view` size, kept `DIALOG_MARGIN` from its edges.
    #[must_use]
    pub fn frame(self, view: Size<Pixels>) -> DialogFrame {
        #[expect(clippy::cast_precision_loss, reason = "a handful of stacked dialogs")]
        let offset = DIALOG_STACK_STEP * self.depth as f32;
        let (anchor, y, max_height) = if self.centered {
            let max_y = (view.height - DIALOG_MARGIN).max(px(0.));
            let y = (view.height / 2. + offset).min(max_y);
            let max_height = (view.height - DIALOG_MARGIN * 2. - offset * 2.).max(px(0.));
            (Anchor::LeftCenter, y, max_height)
        } else {
            let max_top = (view.height - DIALOG_MARGIN).max(px(0.));
            let top = (self.margin_top.unwrap_or(view.height / 10.) + offset)
                .max(DIALOG_MARGIN.min(max_top))
                .min(max_top);
            let max_height = (view.height - top - DIALOG_MARGIN).max(px(0.));
            (Anchor::TopLeft, top, max_height)
        };
        // `max_width` caps the width, so the width centered is the one drawn.
        let width = self
            .width
            .min(self.max_width.unwrap_or(self.width))
            .min((view.width - DIALOG_MARGIN * 2.).max(px(0.)));
        DialogFrame {
            anchor,
            x: (view.width - width) / 2.,
            y,
            width,
            max_height,
        }
    }
}
