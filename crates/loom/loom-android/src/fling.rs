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
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gpui::{GestureTuning, Pixels, Point, ScrollPhysics, TouchId, px};

/// How far a finger travels before its touch is a pan rather than a tap, as in [`tuning`].
///
/// GPUI recognizes pans across the whole window rather than inside scrollables alone, so a tight
/// slop turns thumb roll on corner buttons into a dead scroll. Twelve logical pixels tolerates a
/// one-handed tap while still matching the drawer swipe's start and carrying the full movement
/// into the first scroll step once exceeded.
const TOUCH_SLOP: f32 = 12.;
/// How fast a finger has to be moving when it lets go to fling, in pixels a second.
const MIN_FLING: f32 = 50.;
/// Lower speed threshold used when watching whether GPUI may have launched a fling, so minor
/// timestamp or axis differences never leave GPUI coasting without [`FlingWatch`] knowing.
const WATCH_MIN_FLING: f32 = 30.;
/// gpui's ceiling on a fling's speed, in pixels a second.
const MAX_FLING: f32 = 8000.;
const CRAWL: f32 = 150.;
const SPEED_WINDOW: Duration = Duration::from_millis(100);
const STOPPED: Duration = Duration::from_millis(40);
const WATCH_STOPPED: Duration = Duration::from_millis(60);
const MAX_STEPS: usize = 48;
const DEFAULT_FRICTION: f32 = 0.015;
const DEFAULT_PPI: f32 = 160.;
const NB_SAMPLES: usize = 100;
const INFLEXION: f32 = 0.35;
const START_TENSION: f32 = 0.5;
const END_TENSION: f32 = 1.0;
const P1: f32 = START_TENSION * INFLEXION;
const P2: f32 = 1.0 - END_TENSION * (1.0 - INFLEXION);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ViewConfig {
    pub(crate) touch_slop: f32,
    pub(crate) multi_tap_slop: f32,
    pub(crate) multi_tap_interval: Duration,
    pub(crate) long_press_duration: Duration,
    pub(crate) min_fling_velocity: f32,
    pub(crate) max_fling_velocity: f32,
    pub(crate) scroll_friction: f32,
    pub(crate) pixels_per_inch: f32,
}

impl Default for ViewConfig {
    fn default() -> Self {
        Self {
            touch_slop: TOUCH_SLOP,
            multi_tap_slop: 16.,
            multi_tap_interval: Duration::from_millis(300),
            long_press_duration: Duration::from_millis(400),
            min_fling_velocity: MIN_FLING,
            max_fling_velocity: MAX_FLING,
            scroll_friction: DEFAULT_FRICTION,
            pixels_per_inch: DEFAULT_PPI,
        }
    }
}

impl ViewConfig {
    pub(crate) fn from_android(raw: &[f32; 8], scale: f32) -> Self {
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            1.
        };
        let finite = |v: f32, fallback: f32| if v.is_finite() && v > 0. { v } else { fallback };
        let ms = |v: f32, fallback: u64, min: u64, max: u64| {
            if v.is_finite() && v > 0. {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "clamped positive millisecond timeout"
                )]
                let clamped = (v.round() as u64).clamp(min, max);
                Duration::from_millis(clamped)
            } else {
                Duration::from_millis(fallback)
            }
        };
        let touch_slop = (finite(raw[0], TOUCH_SLOP * scale) / scale).clamp(8., 24.);
        let multi_tap_slop = (finite(raw[1], 16. * scale) / scale).clamp(16., 120.);
        let multi_tap_interval = ms(raw[2], 300, 150, 600);
        let long_press_duration = ms(raw[3], 400, 200, 1000);
        let min_fling_velocity = (finite(raw[4], MIN_FLING * scale) / scale).clamp(25., 200.);
        let max_fling_velocity = (finite(raw[5], MAX_FLING * scale) / scale).clamp(2000., 16000.);
        let scroll_friction = finite(raw[6], DEFAULT_FRICTION).clamp(0.005, 0.05);
        let pixels_per_inch = (finite(raw[7], DEFAULT_PPI * scale) / scale).clamp(100., 240.);
        Self {
            touch_slop,
            multi_tap_slop,
            multi_tap_interval,
            long_press_duration,
            min_fling_velocity,
            max_fling_velocity,
            scroll_friction,
            pixels_per_inch,
        }
    }
}

static VIEW_CONFIG: Mutex<ViewConfig> = Mutex::new(ViewConfig {
    touch_slop: TOUCH_SLOP,
    multi_tap_slop: 16.,
    multi_tap_interval: Duration::from_millis(300),
    long_press_duration: Duration::from_millis(400),
    min_fling_velocity: MIN_FLING,
    max_fling_velocity: MAX_FLING,
    scroll_friction: DEFAULT_FRICTION,
    pixels_per_inch: DEFAULT_PPI,
});

#[cfg(target_os = "android")]
pub(crate) fn set_view_config(config: ViewConfig) {
    *VIEW_CONFIG.lock().unwrap_or_else(PoisonError::into_inner) = config;
}

pub(crate) fn view_config() -> ViewConfig {
    *VIEW_CONFIG.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(target_os = "android")]
#[must_use]
pub fn touch_slop() -> f32 {
    view_config().touch_slop
}

/// The feel of touches on Android: gpui's defaults, with Android's 400ms hold.
#[must_use]
pub(crate) fn tuning() -> GestureTuning {
    let config = view_config();
    GestureTuning {
        touch_slop: px(config.touch_slop),
        multi_tap_interval: config.multi_tap_interval,
        multi_tap_slop: px(config.multi_tap_slop),
        long_press_duration: config.long_press_duration,
        scroll_physics: ScrollPhysics::FrictionSpline {
            friction: config.scroll_friction,
            pixels_per_inch: config.pixels_per_inch,
        },
        min_fling_velocity: config.min_fling_velocity,
    }
}

/// One finger's touch and the fling it left, followed the way gpui's recognizer follows them.
#[derive(Debug, Default)]
pub(crate) struct FlingWatch {
    /// The touch id being followed, so secondary pointers do not overwrite its samples.
    active: Option<TouchId>,
    /// Where the finger down now came down, while one is down.
    start: Option<Point<Pixels>>,
    /// Whether the finger down now has gone past the slop, which makes its touch a pan.
    panned: bool,
    /// Whether this touch came down on a fast fling that GPUI caught: GPUI enters `Panning` on
    /// any sub-slop jitter from `Caught`, so lifting without panning must kill any phantom fling.
    caught: bool,
    /// The finger's recent steps, for its speed when it lets go.
    steps: VecDeque<(Instant, Point<Pixels>)>,
    /// When the last pan let go, and how fast its fling set off, in pixels a second.
    fling: Option<(Instant, f32)>,
}

impl FlingWatch {
    /// A finger with `id` comes down at `at` at `now`: whether to stop the fling before gpui sees
    /// it, so the touch can tap or hold.
    pub(crate) fn down(&mut self, id: TouchId, at: Point<Pixels>, now: Instant) -> bool {
        self.active = Some(id);
        self.start = Some(at);
        self.panned = false;
        self.caught = false;
        self.steps.clear();
        self.steps.push_back((now, at));
        let Some((from, speed)) = self.fling.take() else {
            return false;
        };
        if speed_at(speed, now.saturating_duration_since(from)) < CRAWL {
            true
        } else {
            self.caught = true;
            false
        }
    }

    /// The finger with `id` moves to `at` at `now`.
    pub(crate) fn moved(&mut self, id: TouchId, at: Point<Pixels>, now: Instant) {
        if self.active != Some(id) {
            return;
        }
        let Some(start) = self.start else {
            return;
        };
        let travel = at - start;
        let slop = view_config().touch_slop;
        self.panned |= f32::from(travel.x).hypot(f32::from(travel.y)) > slop;
        self.steps.push_back((now, at));
        while self.steps.len() > MAX_STEPS {
            self.steps.pop_front();
        }
    }

    /// The finger with `id` lets go at `now`: returns whether the platform must immediately stop
    /// any phantom fling GPUI may have started from sub-slop jitter after catching a fast fling.
    pub(crate) fn up(&mut self, id: TouchId, now: Instant) -> bool {
        if self.active != Some(id) {
            return false;
        }
        self.active = None;
        self.start = None;
        let caught = std::mem::take(&mut self.caught);
        let panned = std::mem::take(&mut self.panned);
        if !panned {
            return caught;
        }
        let stopped = self
            .steps
            .back()
            .is_none_or(|&(last, _)| now.saturating_duration_since(last) > WATCH_STOPPED);
        let speed = if stopped { 0. } else { speed(&self.steps) };
        let config = view_config();
        let watch_min = WATCH_MIN_FLING.min(config.min_fling_velocity * 0.6);
        self.fling = (speed >= watch_min).then(|| (now, speed.min(config.max_fling_velocity)));
        false
    }

    /// The touch was cancelled: it leaves no fling.
    pub(crate) fn cancel(&mut self) {
        self.active = None;
        self.start = None;
        self.panned = false;
        self.caught = false;
    }

    /// The platform stopped the last pan's fling, so the next touch has none to stop.
    pub(crate) fn stopped(&mut self) {
        self.fling = None;
    }
}

static SPLINE_POSITION: LazyLock<[f32; NB_SAMPLES + 1]> = LazyLock::new(|| {
    let mut spline_position = [0f32; NB_SAMPLES + 1];
    let mut x_min = 0f32;
    for (i, sample) in spline_position.iter_mut().take(NB_SAMPLES).enumerate() {
        #[expect(clippy::cast_precision_loss, reason = "sample index is at most 100")]
        let alpha = i as f32 / NB_SAMPLES as f32;
        let mut x_max = 1f32;
        let (x, coefficient) = loop {
            let x = f32::midpoint(x_min, x_max);
            let coefficient = 3. * x * (1. - x);
            let time = coefficient * ((1. - x) * P1 + x * P2) + x * x * x;
            if (time - alpha).abs() < 1e-5 {
                break (x, coefficient);
            }
            if time > alpha {
                x_max = x;
            } else {
                x_min = x;
            }
        };
        *sample = coefficient * ((1. - x) * START_TENSION + x) + x * x * x;
    }
    spline_position[NB_SAMPLES] = 1.;
    spline_position
});

/// How fast a fling that set off at `speed` is going `elapsed` later.
fn speed_at(speed: f32, elapsed: Duration) -> f32 {
    if speed <= 0. {
        return 0.;
    }
    let config = view_config();
    let rate = 0.78f64.ln() / 0.9f64.ln();
    let physical = 9.80665 * 39.37 * f64::from(config.pixels_per_inch) * 0.84;
    let deceleration = (f64::from(INFLEXION) * f64::from(speed)
        / (f64::from(config.scroll_friction) * physical))
        .ln();
    let duration_secs = (deceleration / (rate - 1.)).exp();
    if !duration_secs.is_finite() || duration_secs <= 0. {
        return 0.;
    }
    let elapsed_secs = elapsed.as_secs_f64();
    if elapsed_secs >= duration_secs {
        return 0.;
    }
    let total_distance =
        f64::from(config.scroll_friction) * physical * (rate / (rate - 1.) * deceleration).exp();
    let progress = (elapsed_secs / duration_secs).clamp(0., 1.);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "progress is clamped to 0..=1"
    )]
    let index = ((NB_SAMPLES as f64 * progress) as usize).min(NB_SAMPLES - 1);
    let velocity_coeff =
        f64::from(SPLINE_POSITION[index + 1] - SPLINE_POSITION[index]) * NB_SAMPLES as f64;
    #[expect(clippy::cast_possible_truncation, reason = "fling velocity in f32")]
    let current = ((total_distance / duration_secs) * velocity_coeff).max(0.) as f32;
    current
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

    use gpui::{TouchId, point, px};

    use super::FlingWatch;

    /// A flick down the screen, 60 pixels a frame for six frames, let go at once. When it let go.
    fn flick(watch: &mut FlingWatch, id: u64, start: Instant) -> Instant {
        let id = TouchId(id);
        assert!(!watch.down(id, point(px(100.), px(100.)), start));
        let mut now = start;
        for frame in 1..=6 {
            now = start + Duration::from_millis(16 * frame);
            watch.moved(id, point(px(100.), px(100. + 60. * frame as f32)), now);
        }
        assert!(!watch.up(id, now));
        now
    }

    #[test]
    fn a_touch_right_after_a_flick_only_stops_it() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        assert!(!watch.down(
            TouchId(2),
            point(px(50.), px(50.)),
            up + Duration::from_millis(200)
        ));
    }

    #[test]
    fn a_touch_once_the_flick_has_slowed_to_a_crawl_taps() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        // 3750 px/s · 0.998^1600 ≈ 150 px/s.
        assert!(watch.down(
            TouchId(2),
            point(px(50.), px(50.)),
            up + Duration::from_millis(1700)
        ));
    }

    #[test]
    fn a_fling_already_stopped_is_not_stopped_again() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        watch.stopped();
        assert!(!watch.down(
            TouchId(2),
            point(px(50.), px(50.)),
            up + Duration::from_millis(1700)
        ));
    }

    #[test]
    fn a_tap_or_a_pan_that_stopped_leaves_no_fling() {
        let mut watch = FlingWatch::default();
        let now = Instant::now();
        let id = TouchId(1);
        watch.down(id, point(px(10.), px(10.)), now);
        watch.moved(id, point(px(12.), px(11.)), now + Duration::from_millis(30));
        assert!(!watch.up(id, now + Duration::from_millis(60)));
        assert!(!watch.down(
            TouchId(2),
            point(px(10.), px(10.)),
            now + Duration::from_millis(100)
        ));

        let mut watch = FlingWatch::default();
        watch.down(id, point(px(100.), px(100.)), now);
        watch.moved(
            id,
            point(px(100.), px(300.)),
            now + Duration::from_millis(16),
        );
        // The finger rests a while before it lets go.
        assert!(!watch.up(id, now + Duration::from_millis(300)));
        assert!(!watch.down(
            TouchId(2),
            point(px(10.), px(10.)),
            now + Duration::from_millis(320)
        ));
    }

    #[test]
    fn a_fling_is_stopped_for_one_touch_only() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        let second = TouchId(2);
        assert!(watch.down(
            second,
            point(px(50.), px(50.)),
            up + Duration::from_millis(1700)
        ));
        assert!(!watch.up(second, up + Duration::from_millis(1750)));
        assert!(!watch.down(
            TouchId(3),
            point(px(50.), px(50.)),
            up + Duration::from_millis(1800)
        ));
    }

    #[test]
    fn catching_a_fast_fling_with_sub_slop_jitter_signals_stop_on_release() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        let tap = TouchId(2);
        let at = up + Duration::from_millis(200);
        // Too fast to treat as a crawl: GPUI catches the fling.
        assert!(!watch.down(tap, point(px(50.), px(50.)), at));
        // Tiny sub-slop finger jitter (2dp in 16ms = 125 px/s) would otherwise launch a
        // phantom momentum fling in GPUI's Caught -> Panning transition.
        watch.moved(tap, point(px(52.), px(50.)), at + Duration::from_millis(16));
        // Lifting without panning asks the window to kill any phantom momentum immediately.
        assert!(watch.up(tap, at + Duration::from_millis(16)));
        // The next tap starts from a clean slate with no lingering fling.
        assert!(!watch.down(
            TouchId(3),
            point(px(50.), px(50.)),
            at + Duration::from_millis(100)
        ));
    }

    #[test]
    fn catching_a_fast_fling_and_dragging_past_slop_tracks_the_new_fling() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        let drag = TouchId(2);
        let start = up + Duration::from_millis(200);
        assert!(!watch.down(drag, point(px(100.), px(100.)), start));
        let mut now = start;
        for frame in 1..=4 {
            now = start + Duration::from_millis(16 * frame);
            watch.moved(drag, point(px(100.), px(100. + 60. * frame as f32)), now);
        }
        assert!(!watch.up(drag, now));
        // The new fling is tracked and eventually slows to a crawl.
        assert!(watch.down(
            TouchId(3),
            point(px(50.), px(50.)),
            now + Duration::from_millis(1700)
        ));
    }

    #[test]
    fn secondary_pointer_moves_do_not_corrupt_primary_touch() {
        let mut watch = FlingWatch::default();
        let now = Instant::now();
        let primary = TouchId(1);
        let secondary = TouchId(2);
        watch.down(primary, point(px(10.), px(10.)), now);
        watch.moved(
            secondary,
            point(px(10.), px(400.)),
            now + Duration::from_millis(16),
        );
        assert!(!watch.up(secondary, now + Duration::from_millis(20)));
        assert!(!watch.up(primary, now + Duration::from_millis(32)));
        assert!(!watch.down(
            TouchId(3),
            point(px(10.), px(10.)),
            now + Duration::from_millis(60)
        ));
    }

    #[test]
    fn view_config_normalizes_and_clamps_android_metrics() {
        let cfg = super::ViewConfig::from_android(
            &[30., 300., 300., 400., 150., 24000., 0.015, 450.],
            3.0,
        );
        assert!((cfg.touch_slop - 10.).abs() < 1e-3);
        assert!((cfg.multi_tap_slop - 100.).abs() < 1e-3);
        assert_eq!(cfg.multi_tap_interval, Duration::from_millis(300));
        assert_eq!(cfg.long_press_duration, Duration::from_millis(400));
        assert!((cfg.min_fling_velocity - 50.).abs() < 1e-3);
        assert!((cfg.max_fling_velocity - 8000.).abs() < 1e-3);
        assert!((cfg.scroll_friction - 0.015).abs() < 1e-5);
        assert!((cfg.pixels_per_inch - 150.).abs() < 1e-3);

        let tuned = super::tuning();
        assert!(matches!(
            tuned.scroll_physics,
            gpui::ScrollPhysics::FrictionSpline { .. }
        ));
    }

    #[test]
    fn a_touch_inside_the_fling_taps_only_once_it_has_slowed_below_the_crawl() {
        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        let above = super::speed_at(3750., Duration::from_millis(1250));
        assert!(above > super::CRAWL && above < 200., "{above}");
        assert!(!watch.down(
            TouchId(2),
            point(px(50.), px(50.)),
            up + Duration::from_millis(1250)
        ));

        let mut watch = FlingWatch::default();
        let up = flick(&mut watch, 1, Instant::now());
        let below = super::speed_at(3750., Duration::from_millis(1325));
        assert!(below > 0. && below < super::CRAWL, "{below}");
        assert!(watch.down(
            TouchId(2),
            point(px(50.), px(50.)),
            up + Duration::from_millis(1325)
        ));
    }
}
