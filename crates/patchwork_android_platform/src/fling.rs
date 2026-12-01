//! Lets a touch tap or hold once the fling of the pan before it has slowed to a crawl.
//!
//! gpui keeps a fling's momentum running until it falls below 10 pixels a second, more than two
//! seconds after a quick flick, and it runs whether or not anything on the screen moves with it:
//! a list already at its end, a list too short to scroll, the app's menu that took a sideways
//! swipe. A touch while momentum runs only stops it, so it never taps and never holds. That read
//! as taps that need a firm, second press to register.
//!
//! The platform watches each pan as gpui does and works out how fast its fling is still going.
//! When a finger comes down on a fling that has slowed to a crawl, the platform stops the fling
//! first, and the touch is a tap or a hold as usual. A finger on a fling still moving fast only
//! stops it, as on Android and iOS. A fling the app took for its own gesture, which moves nothing,
//! the platform stops as soon as the finger lets go.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::{GestureTuning, Pixels, Point, ScrollPhysics, px};

/// How far a finger travels before its touch is a pan rather than a tap, as in [`tuning`].
const TOUCH_SLOP: f32 = 8.;
/// How fast a finger has to be moving when it lets go to fling, in pixels a second.
const MIN_FLING: f32 = 50.;
/// gpui's ceiling on a fling's speed, in pixels a second.
const MAX_FLING: f32 = 8000.;
/// How much of a fling's speed is left after each millisecond, `UIScrollView`'s rate.
const DECAY_PER_MS: f32 = 0.998;
/// The speed, in pixels a second, below which a fling counts as a crawl: about two pixels a
/// frame, too slow to aim a tap against.
const CRAWL: f32 = 150.;
/// How far back the steps that measure a finger's speed reach, as in gpui.
const SPEED_WINDOW: Duration = Duration::from_millis(100);
/// A gap between steps longer than this means the finger had stopped, as in gpui.
const STOPPED: Duration = Duration::from_millis(40);
/// The most steps kept for a finger's speed.
const MAX_STEPS: usize = 20;

/// The feel of touches on Android: gpui's defaults, with Android's 400ms hold.
#[must_use]
pub(crate) fn tuning() -> GestureTuning {
    GestureTuning {
        touch_slop: px(TOUCH_SLOP),
        long_press_duration: Duration::from_millis(400),
        scroll_physics: ScrollPhysics::Exponential {
            decay_per_ms: DECAY_PER_MS,
        },
        min_fling_velocity: MIN_FLING,
        ..GestureTuning::default()
    }
}

/// One finger's touch and the fling it left, followed the way gpui's recognizer follows them.
#[derive(Debug, Default)]
pub(crate) struct FlingWatch {
    /// Where the finger down now came down, while one is down.
    start: Option<Point<Pixels>>,
    /// Whether the finger down now has gone past the slop, which makes its touch a pan.
    panned: bool,
    /// The finger's recent steps, for its speed when it lets go.
    steps: VecDeque<(Instant, Point<Pixels>)>,
    /// When the last pan let go, and how fast its fling set off, in pixels a second.
    fling: Option<(Instant, f32)>,
}

impl FlingWatch {
    /// A finger comes down at `at` at `now`: whether to stop the fling before gpui sees it, so
    /// the touch can tap or hold.
    pub(crate) fn down(&mut self, at: Point<Pixels>, now: Instant) -> bool {
        self.start = Some(at);
        self.panned = false;
        self.steps.clear();
        self.steps.push_back((now, at));
        self.fling.take().is_some_and(|(from, speed)| {
            speed_at(speed, now.saturating_duration_since(from)) < CRAWL
        })
    }

    /// The finger moves to `at` at `now`.
    pub(crate) fn moved(&mut self, at: Point<Pixels>, now: Instant) {
        let Some(start) = self.start else {
            return;
        };
        let travel = at - start;
        self.panned |= f32::from(travel.x).hypot(f32::from(travel.y)) > TOUCH_SLOP;
        self.steps.push_back((now, at));
        while self.steps.len() > MAX_STEPS {
            self.steps.pop_front();
        }
    }

    /// The finger lets go at `now`: a pan that was still moving leaves a fling.
    pub(crate) fn up(&mut self, now: Instant) {
        self.start = None;
        if !std::mem::take(&mut self.panned) {
            return;
        }
        let stopped = self
            .steps
            .back()
            .is_none_or(|&(last, _)| now.saturating_duration_since(last) > STOPPED);
        let speed = if stopped { 0. } else { speed(&self.steps) };
        self.fling = (speed >= MIN_FLING).then(|| (now, speed.min(MAX_FLING)));
    }

    /// The touch was cancelled: it leaves no fling.
    pub(crate) fn cancel(&mut self) {
        self.start = None;
        self.panned = false;
    }

    /// The platform stopped the last pan's fling, so the next touch has none to stop.
    pub(crate) fn stopped(&mut self) {
        self.fling = None;
    }
}

/// How fast a fling that set off at `speed` is going `elapsed` later.
fn speed_at(speed: f32, elapsed: Duration) -> f32 {
    speed * DECAY_PER_MS.powf(elapsed.as_secs_f32() * 1000.)
}

/// How fast the finger was moving at its last step, in pixels a second.
///
/// It fits a parabola through the steps of the last 100ms by least squares and takes its slope at
/// the newest one, as gpui's `VelocityTracker` does, since a flick is still speeding up when the
/// finger lets go.
fn speed(steps: &VecDeque<(Instant, Point<Pixels>)>) -> f32 {
    let Some(&(newest, _)) = steps.back() else {
        return 0.;
    };
    let mut times = Vec::new();
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut previous = newest;
    for &(time, at) in steps.iter().rev() {
        if newest.duration_since(time) > SPEED_WINDOW || previous.duration_since(time) > STOPPED {
            break;
        }
        previous = time;
        times.push(-newest.duration_since(time).as_secs_f64());
        xs.push(f64::from(f32::from(at.x)));
        ys.push(f64::from(f32::from(at.y)));
    }
    let endpoint = |values: &[f64]| {
        let span = -times.last().copied().unwrap_or(0.);
        if span <= f64::EPSILON {
            return 0.;
        }
        (values.first().copied().unwrap_or(0.) - values.last().copied().unwrap_or(0.)) / span
    };
    let along = |values: &[f64]| {
        if times.len() < 3 {
            return endpoint(values);
        }
        slope_at_newest(&times, values).unwrap_or_else(|| endpoint(values))
    };
    along(&xs).hypot(along(&ys)) as f32
}

/// The slope at `t = 0` of the parabola `v = a0 + a1·t + a2·t²` that fits `values` at `times`
/// best: `a1`, by Cramer's rule on the normal equations. `None` when the steps are too alike to
/// fit. From gpui's `quadratic_velocity_at_newest` (Apache-2.0).
fn slope_at_newest(times: &[f64], values: &[f64]) -> Option<f64> {
    let count = times.len() as f64;
    let (mut t1, mut t2, mut t3, mut t4) = (0., 0., 0., 0.);
    let (mut v, mut vt, mut vt2) = (0., 0., 0.);
    for (&time, &value) in times.iter().zip(values) {
        let squared = time * time;
        t1 += time;
        t2 += squared;
        t3 += squared * time;
        t4 += squared * squared;
        v += value;
        vt += value * time;
        vt2 += value * squared;
    }
    let determinant =
        count * (t2 * t4 - t3 * t3) - t1 * (t1 * t4 - t3 * t2) + t2 * (t1 * t3 - t2 * t2);
    if determinant.abs() < 1e-12 {
        return None;
    }
    let linear = count * (vt * t4 - t3 * vt2) - v * (t1 * t4 - t3 * t2) + t2 * (t1 * vt2 - vt * t2);
    Some(linear / determinant)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::{point, px};

    use super::FlingWatch;

    /// A flick down the screen, 60 pixels a frame for six frames, let go at once. When it let go.
    fn flick(watch: &mut FlingWatch, start: Instant) -> Instant {
        assert!(!watch.down(point(px(100.), px(100.)), start));
        let mut now = start;
        for frame in 1..=6 {
            now = start + Duration::from_millis(16 * frame);
            watch.moved(point(px(100.), px(100. + 60. * frame as f32)), now);
        }
        watch.up(now);
        now
    }

    #[test]
    fn a_touch_right_after_a_flick_only_stops_it() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, Instant::now());
        assert!(!watch.down(point(px(50.), px(50.)), up + Duration::from_millis(200)));
    }

    #[test]
    fn a_touch_once_the_flick_has_slowed_to_a_crawl_taps() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, Instant::now());
        // 3750 px/s · 0.998^1600 ≈ 150 px/s.
        assert!(watch.down(point(px(50.), px(50.)), up + Duration::from_millis(1700)));
    }

    #[test]
    fn a_fling_already_stopped_is_not_stopped_again() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, Instant::now());
        watch.stopped();
        assert!(!watch.down(point(px(50.), px(50.)), up + Duration::from_millis(1700)));
    }

    #[test]
    fn a_tap_or_a_pan_that_stopped_leaves_no_fling() {
        let mut watch = FlingWatch::default();
        let now = Instant::now();
        watch.down(point(px(10.), px(10.)), now);
        watch.moved(point(px(12.), px(11.)), now + Duration::from_millis(30));
        watch.up(now + Duration::from_millis(60));
        assert!(!watch.down(point(px(10.), px(10.)), now + Duration::from_millis(100)));

        let mut watch = FlingWatch::default();
        watch.down(point(px(100.), px(100.)), now);
        watch.moved(point(px(100.), px(300.)), now + Duration::from_millis(16));
        // The finger rests a while before it lets go.
        watch.up(now + Duration::from_millis(300));
        assert!(!watch.down(point(px(10.), px(10.)), now + Duration::from_millis(320)));
    }

    #[test]
    fn a_fling_is_stopped_for_one_touch_only() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, Instant::now());
        assert!(watch.down(point(px(50.), px(50.)), up + Duration::from_millis(1700)));
        watch.up(up + Duration::from_millis(1750));
        assert!(!watch.down(point(px(50.), px(50.)), up + Duration::from_millis(1800)));
    }
}
