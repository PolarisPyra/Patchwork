//! Pull to refresh for the phone's lists. Dragging a list down past its top opens a gap above
//! the page's title with a row of faint dots, and letting go once the gap is tall enough loads
//! the lists anew. While they load a short comet of brighter dots sweeps along the row; when they
//! are done the dots gather into a disc that pops, sparks and shows a check with "Up to date",
//! and the gap closes. It is drawn in the page's own text colors on the page's background, so it
//! reads as part of the page rather than a banner over it. The gap follows the finger, and eases to its next height once the finger lifts.
//! After a refresh, "Up to date" fades out first and only then does the gap close, so the rows never
//! slide up over it.

// Rust guideline compliant 2026-10-09

use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use gpui::component::{h_flex, v_flex};
use gpui::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    ScrollDelta, ScrollEvent, ScrollHandle, StatefulInteractiveElement as _, Styled as _,
    TouchPhase, Window, div, px,
};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_sm};

/// How far the gap opens for each pixel the finger drags, so the pull feels heavier than a
/// scroll.
const RESISTANCE: f32 = 0.5;

/// How tall the gap must be when the finger lifts for the lists to load again.
const TRIGGER: f32 = 64.;

/// The tallest the gap opens, however far the finger goes.
const STRETCH: f32 = 96.;

/// How tall the gap stays while the lists load and while "Up to date" shows.
const LOADING: f32 = 56.;

/// How long the gap takes to ease to its next height once the finger lifts.
const SETTLE: Duration = Duration::from_millis(280);

/// How long the gap takes to close once "Up to date" has faded.
const CLOSE: Duration = Duration::from_millis(420);

/// How long the comet sweeps after a refresh starts before the lists count as loaded. The
/// session says nothing when its answers arrive, so this is long enough for a computer on the
/// same network to answer.
const HOLD: Duration = Duration::from_millis(900);

/// How many dots the row has.
const DOTS: usize = 9;

/// The distance between two dots' centers.
const DOT_STEP: f32 = 14.;

/// A dot's size when unlit, and the size the comet's head grows it to.
const DOT_SMALL: f32 = 3.;
const DOT_LIT: f32 = 6.;

/// How many dots the comet lights at once, its head brightest.
const COMET: f32 = 3.;

/// How long the comet takes to cross the row.
const SWEEP: Duration = Duration::from_millis(720);

/// The green disc's size once it has popped.
const DISC: f32 = 22.;

/// The width "Up to date" takes beside the disc, with the gap before it.
const LABEL_WIDTH: f32 = 86.;

/// The done animation's beats, in milliseconds since the lists were loaded: the dots gather,
/// the disc pops, the sparks fly, the check shows, the label slides out.
const GATHER_MS: f32 = 160.;
const POP_MS: (f32, f32) = (120., 420.);
const SPARK_MS: (f32, f32) = (180., 620.);
const CHECK_MS: (f32, f32) = (300., 450.);
const LABEL_MS: (f32, f32) = (420., 640.);

/// How long "Up to date" shows before it fades.
const DONE_SHOW: Duration = Duration::from_millis(1300);

/// How long "Up to date" takes to fade before the gap closes.
const FADE: Duration = Duration::from_millis(220);

/// What one scroll event did to a pull.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Nothing changed.
    Ignored,
    /// The gap changed size, so the screen draws again.
    Moved,
    /// The finger lifted far enough: load the lists again.
    Refresh,
}

/// One timed move of the gap's height, from `from` to `to` along `curve`.
#[derive(Debug, Clone, Copy)]
struct Tween {
    /// The height it starts at.
    from: f32,
    /// The height it ends at.
    to: f32,
    /// When it started.
    start: Instant,
    /// How long it takes.
    length: Duration,
    /// How far along the height is for a share of the time, both from 0 to 1.
    curve: fn(f32) -> f32,
}

impl Tween {
    /// The height at `now`, and whether the move has finished.
    fn at(&self, now: Instant) -> (f32, bool) {
        let share =
            now.saturating_duration_since(self.start).as_secs_f32() / self.length.as_secs_f32();
        if share >= 1. {
            (self.to, true)
        } else {
            (
                self.from + (self.to - self.from) * (self.curve)(share),
                false,
            )
        }
    }
}

/// A list's scroll position and how far it is pulled down past its top.
#[derive(Debug, Default)]
pub(crate) struct Pull {
    /// The list's scroll position.
    scroll: ScrollHandle,
    /// How far the finger dragged down past the top, in pixels.
    dragged: f32,
    /// Whether a finger is on the list.
    touching: bool,
    /// Whether the lists are loading again.
    refreshing: bool,
    /// The gap's height as drawn, which eases toward [`Pull::gap`] once the finger lifts.
    shown: f32,
    /// The move easing the gap toward its height, while there is one.
    tween: Option<Tween>,
    /// When the comet started sweeping, from the first frame after a refresh.
    loading_since: Option<Instant>,
    /// When the lists were loaded: the gap shows "Up to date" from then until it has closed.
    done_since: Option<Instant>,
}

impl Pull {
    /// The list's scroll position, for its `track_scroll`.
    pub(crate) fn scroll(&self) -> &ScrollHandle {
        &self.scroll
    }

    /// Ends any pull a finger had in flight without refreshing, as when the menu shuts mid-drag.
    pub(crate) fn cancel(&mut self) {
        self.step(TouchPhase::Cancelled, 0., false);
    }

    #[cfg(test)]
    pub(crate) fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    #[cfg(test)]
    pub(crate) fn shown(&self) -> f32 {
        self.shown
    }

    /// How tall the gap above the rows should be.
    fn gap(&self) -> f32 {
        if self.refreshing {
            LOADING
        } else {
            (self.dragged * RESISTANCE).min(STRETCH)
        }
    }

    /// Whether lifting the finger now loads the lists again.
    fn armed(&self) -> bool {
        self.dragged * RESISTANCE >= TRIGGER
    }

    /// Takes one step of a touch scroll that moves the rows `dy` pixels down, `top` telling
    /// whether the list sat at its top before it.
    ///
    /// A pull starts only at the top and only with a finger on the list, so a fling that
    /// reaches the top on its own does not refresh.
    fn step(&mut self, phase: TouchPhase, dy: f32, top: bool) -> Step {
        match phase {
            TouchPhase::Started => {
                self.touching = !self.refreshing;
                self.dragged = 0.;
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if !self.touching {
                    return Step::Ignored;
                }
                self.touching = false;
                let refresh = phase == TouchPhase::Ended && self.armed();
                let pulled = self.dragged > 0.;
                self.dragged = 0.;
                if refresh {
                    self.refreshing = true;
                    self.loading_since = None;
                    self.done_since = None;
                    return Step::Refresh;
                }
                return if pulled { Step::Moved } else { Step::Ignored };
            }
            TouchPhase::Moved => {}
        }
        if !self.touching || (self.dragged == 0. && !(top && dy > 0.)) {
            return Step::Ignored;
        }
        let before = self.dragged;
        self.dragged = (self.dragged + dy).max(0.);
        if (self.dragged - before).abs() < f32::EPSILON {
            Step::Ignored
        } else {
            Step::Moved
        }
    }

    /// Takes a scroll event the list has already applied to its position. While pulled, it
    /// holds the rows at the top, so dragging back up closes the gap before the rows move.
    fn take(&mut self, event: &ScrollEvent) -> Step {
        let ScrollDelta::Pixels(delta) = event.delta else {
            return Step::Ignored;
        };
        let dy = delta.y.as_f32();
        let mut offset = self.scroll.offset();
        // The list adds the step to its position first and clamps it only when it draws, so the
        // position before the step is the one now less the step.
        let top = offset.y.as_f32() - dy >= -0.5;
        let step = self.step(event.touch_phase, dy, top);
        if self.dragged > 0. && offset.y != px(0.) {
            offset.y = px(0.);
            self.scroll.set_offset(offset);
        }
        step
    }

    /// The lists are loaded at `now`: the comet gives way to "Up to date", and the gap closes
    /// [`DONE_SHOW`] later.
    fn settle(&mut self, now: Instant) {
        if self.refreshing {
            self.done_since = Some(now);
        }
    }

    /// What the gap shows at `now`.
    fn mark(&self, now: Instant) -> Mark {
        match (self.done_since, self.loading_since) {
            (Some(done), _) => Mark::Done(ms_since(done, now)),
            (None, Some(start)) => Mark::Comet(sweep(now.saturating_duration_since(start))),
            (None, None) if self.refreshing => Mark::Comet(0.),
            (None, None) => Mark::Dots((self.shown / TRIGGER).min(1.)),
        }
    }

    /// Moves the drawn gap one frame toward its height at `now`, and returns whether it still has
    /// further to go. A finger on the list moves it at once; without one it eases.
    fn advance(&mut self, now: Instant) -> bool {
        if self.refreshing && self.loading_since.is_none() {
            self.loading_since = Some(now);
        }
        // "Up to date" fades before the gap starts closing.
        if self
            .done_since
            .is_some_and(|done| now.saturating_duration_since(done) >= DONE_SHOW + FADE)
        {
            self.refreshing = false;
        }
        let target = self.gap();
        if self.touching {
            self.shown = target;
            self.tween = None;
        } else {
            let heading = self.tween.map_or(self.shown, |tween| tween.to);
            if (heading - target).abs() > f32::EPSILON {
                let closing = self.done_since.is_some() && target < self.shown;
                self.tween = Some(Tween {
                    from: self.shown,
                    to: target,
                    start: now,
                    length: if closing { CLOSE } else { SETTLE },
                    curve: if closing { ease_in_out } else { ease_out },
                });
            }
            if let Some(tween) = self.tween {
                let (height, finished) = tween.at(now);
                self.shown = height;
                if finished {
                    self.tween = None;
                }
            }
        }
        if self.shown <= 0. && !self.refreshing {
            self.loading_since = None;
            self.done_since = None;
        }
        let moving = self.tween.is_some();
        // The comet and the done animation move on their own while the gap holds still.
        moving || self.refreshing
    }
}

/// What the gap shows.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Mark {
    /// Faint dots, as bright as the pull is far along, from 0 to 1.
    Dots(f32),
    /// The comet, its head this far along its sweep in dots.
    Comet(f32),
    /// "Up to date", this many milliseconds in.
    Done(f32),
}

/// The milliseconds from `then` to `now`.
fn ms_since(then: Instant, now: Instant) -> f32 {
    now.saturating_duration_since(then).as_secs_f32() * 1000.
}

/// Where the comet's head is after sweeping for `elapsed`, in dots. It enters before the first
/// dot and leaves past the last before it starts again.
fn sweep(elapsed: Duration) -> f32 {
    let lap = elapsed.as_secs_f32() / SWEEP.as_secs_f32();
    lap.fract() * (DOTS as f32 + COMET)
}

/// How lit dot `index` is with the comet's head at `head`: 1 for the head, fading along its
/// tail, 0 for dots it has not reached or has passed.
fn lit(index: usize, head: f32) -> f32 {
    let behind = head - index as f32;
    if (0. ..COMET).contains(&behind) {
        1. - behind.floor() / COMET
    } else {
        0.
    }
}

/// How far an animation running from `span.0` to `span.1` milliseconds is at `ms`, from 0 to 1.
fn progress(ms: f32, span: (f32, f32)) -> f32 {
    ((ms - span.0) / (span.1 - span.0)).clamp(0., 1.)
}

/// Starts fast and slows into the end.
fn ease_out(x: f32) -> f32 {
    1. - (1. - x).powi(3)
}

/// Starts slowly, speeds up, and slows into the end.
fn ease_in_out(x: f32) -> f32 {
    if x < 0.5 {
        4. * x.powi(3)
    } else {
        1. - (-2. * x + 2.).powi(3) / 2.
    }
}

/// Overshoots the end a little and settles back, for the disc's pop.
fn ease_out_back(x: f32) -> f32 {
    const C1: f32 = 1.70158;
    const C3: f32 = C1 + 1.;
    1. + C3 * (x - 1.).powi(3) + C1 * (x - 1.).powi(2)
}

/// A scroll listener for a pulled list: it calls `reload` when the finger lets go far enough,
/// and redraws the view `V` as the gap changes. `pull` finds the view's [`Pull`].
pub(crate) fn on_pull<V: 'static>(
    pull: fn(&mut V) -> &mut Pull,
    reload: fn(&mut App),
    cx: &mut Context<'_, V>,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    cx.listener(
        move |view, event: &ScrollEvent, _, cx| match pull(view).take(event) {
            Step::Ignored => {}
            Step::Moved => {
                if event.touch_phase == TouchPhase::Ended {
                    crate::absorb_fling(cx);
                }
                cx.notify();
            }
            Step::Refresh => {
                crate::absorb_fling(cx);
                reload(cx);
                cx.notify();
                cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(HOLD).await;
                    let _ = view.update(cx, |view, cx| {
                        pull(view).settle(Instant::now());
                        cx.notify();
                    });
                })
                .detach();
            }
        },
    )
}

/// The gap above a pulled list's page title, empty while nothing is pulled: faint dots as the list is
/// pulled, the comet while the lists load, then "Up to date". While anything in it moves it asks
/// `window` for the next frame.
pub(crate) fn pull_gap(
    pull: &mut Pull,
    t: &Theme,
    window: &mut Window,
) -> impl IntoElement + use<> {
    let now = Instant::now();
    if pull.advance(now) {
        window.request_animation_frame();
    }
    let gap = pull.shown;
    let mark = pull.mark(now);
    let (content, label) = match mark {
        _ if gap <= 0. => (None, "Refreshing"),
        Mark::Dots(reach) => (Some(dot_row(|_| 0., reach, 0., t)), "Pull to refresh"),
        Mark::Comet(head) => (Some(dot_row(|i| lit(i, head), 1., 0., t)), "Refreshing"),
        Mark::Done(ms) if ms < GATHER_MS => (
            Some(dot_row(|_| 0., 1., ease_out(ms / GATHER_MS), t)),
            "Up to date",
        ),
        Mark::Done(ms) => (Some(up_to_date(ms, t)), "Up to date"),
    };
    // "Up to date" fades out after it has shown, before the gap closes over it.
    let shown_ms = DONE_SHOW.as_secs_f32() * 1000.;
    let opacity = match mark {
        Mark::Done(ms) => 1. - progress(ms, (shown_ms, shown_ms + FADE.as_secs_f32() * 1000.)),
        Mark::Dots(_) | Mark::Comet(_) => 1.,
    };
    let content = content.map(|content| div().opacity(opacity).child(content));
    v_flex()
        .id("pull")
        .role(Role::Status)
        .aria_label(label)
        .flex_none()
        .w_full()
        .h(px(gap))
        .overflow_hidden()
        .items_center()
        .justify_center()
        .children(content)
}

/// The row of dots: dot `i` lit `lit(i)` from 0 to 1, the unlit ones `faint` from 0 to 1, and
/// all of them `gathered` from 0 to 1 of the way into the middle, brightening as they go.
fn dot_row(lit: impl Fn(usize) -> f32, faint: f32, gathered: f32, t: &Theme) -> AnyElement {
    let width = DOT_STEP * DOTS as f32;
    let middle = width / 2.;
    let dots = (0..DOTS).map(|i| {
        let level = lit(i);
        let size = DOT_SMALL + (DOT_LIT - DOT_SMALL) * level.max(gathered);
        let home = DOT_STEP * (i as f32 + 0.5);
        let x = home + (middle - home) * gathered;
        let color = if gathered > 0. {
            mix(t.text_subtle, t.text_muted, gathered)
        } else if level > 0. {
            mix(t.text_subtle, t.text_muted, level)
        } else {
            t.text.opacity(0.18 * faint)
        };
        div()
            .absolute()
            .left(px(x - size / 2.))
            .top(px(DISC / 2. - size / 2.))
            .size(px(size))
            .rounded_full()
            .bg(color)
    });
    div()
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(DISC))
        .children(dots)
        .into_any_element()
}

/// The disc that pops with sparks and a check, and "Up to date" sliding out beside it, `ms`
/// milliseconds after the lists were loaded.
fn up_to_date(ms: f32, t: &Theme) -> AnyElement {
    let pop = ease_out_back(progress(ms, POP_MS));
    // The gathered dot is already DOT_LIT across, so the disc grows from there.
    let size = DOT_LIT + (DISC - DOT_LIT) * pop;
    let spark = progress(ms, SPARK_MS);
    let check = progress(ms, CHECK_MS);
    let slide = ease_out(progress(ms, LABEL_MS));
    let sparks = (spark > 0. && spark < 1.).then(|| {
        (0..8).flat_map(move |ray| {
            let angle = ray as f32 / 8. * TAU;
            let reach = DISC / 2. + 3. + 9. * ease_out(spark);
            [0., 4.].map(|back| {
                let r = reach - back;
                div()
                    .absolute()
                    .left(px(DISC / 2. + r * angle.cos() - 1.))
                    .top(px(DISC / 2. + r * angle.sin() - 1.))
                    .size(px(2.))
                    .rounded_full()
                    .bg(t.text_muted.opacity(1. - spark))
            })
        })
    });
    let disc = div()
        .relative()
        .flex_none()
        .size(px(DISC))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .flex_none()
                .size(px(size))
                .rounded_full()
                .bg(t.text_muted)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    icon(IconName::Check, 14.)
                        .text_color(t.bg_app)
                        .opacity(check),
                ),
        )
        .children(sparks.into_iter().flatten());
    h_flex()
        .h(px(DISC))
        .child(disc)
        .child(
            div()
                .flex_none()
                .w(px(LABEL_WIDTH * slide))
                .overflow_hidden()
                .pl_2()
                .whitespace_nowrap()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .opacity(slide)
                .child("Up to date"),
        )
        .into_any_element()
}

/// The color `amount` from 0 to 1 of the way from `from` to `to`.
fn mix(from: Hsla, to: Hsla, amount: f32) -> Hsla {
    let from = gpui::Rgba::from(from);
    let to = gpui::Rgba::from(to);
    let lerp = |a: f32, b: f32| a + (b - a) * amount;
    gpui::Rgba {
        r: lerp(from.r, to.r),
        g: lerp(from.g, to.g),
        b: lerp(from.b, to.b),
        a: lerp(from.a, to.a),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drags `pull` by each step in `steps` with the list at `top`, then lifts the finger.
    fn drag(pull: &mut Pull, top: bool, steps: &[f32]) -> Step {
        pull.step(TouchPhase::Started, 0., top);
        for dy in steps {
            pull.step(TouchPhase::Moved, *dy, top);
        }
        pull.step(TouchPhase::Ended, 0., top)
    }

    #[test]
    fn a_long_pull_at_the_top_refreshes() {
        let mut pull = Pull::default();
        assert_eq!(drag(&mut pull, true, &[40.; 4]), Step::Refresh);
        assert_eq!(pull.gap(), LOADING);
        let now = Instant::now();
        pull.settle(now);
        pull.advance(now);
        assert_eq!(
            pull.gap(),
            LOADING,
            "up to date shows before the gap closes"
        );
        pull.advance(now + DONE_SHOW);
        assert_eq!(
            pull.gap(),
            LOADING,
            "up to date fades before the gap closes"
        );
        pull.advance(now + DONE_SHOW + FADE);
        assert_eq!(pull.gap(), 0.);
    }

    #[test]
    fn a_short_pull_springs_back_without_refreshing() {
        let mut pull = Pull::default();
        assert_eq!(drag(&mut pull, true, &[40.]), Step::Moved);
        assert!(!pull.refreshing);
        assert_eq!(pull.gap(), 0.);
    }

    #[test]
    fn pulling_below_the_top_scrolls_instead() {
        let mut pull = Pull::default();
        assert_eq!(drag(&mut pull, false, &[40.; 8]), Step::Ignored);
        assert!(!pull.refreshing);
    }

    #[test]
    fn dragging_back_up_closes_the_gap() {
        let mut pull = Pull::default();
        assert_eq!(drag(&mut pull, true, &[100., 60., -100.]), Step::Moved);
        assert!(!pull.refreshing);
    }

    #[test]
    fn the_gap_stops_growing_at_its_stretch() {
        let mut pull = Pull::default();
        pull.step(TouchPhase::Started, 0., true);
        pull.step(TouchPhase::Moved, 1000., true);
        assert_eq!(pull.gap(), STRETCH);
        assert!(pull.armed());
    }

    #[test]
    fn a_fling_reaching_the_top_does_not_pull() {
        let mut pull = Pull::default();
        drag(&mut pull, false, &[10.]);
        // Momentum goes on after the finger lifted, with no new start.
        assert_eq!(pull.step(TouchPhase::Moved, 300., true), Step::Ignored);
        assert_eq!(pull.step(TouchPhase::Ended, 0., true), Step::Ignored);
    }

    #[test]
    fn a_cancelled_pull_does_not_refresh() {
        let mut pull = Pull::default();
        pull.step(TouchPhase::Started, 0., true);
        pull.step(TouchPhase::Moved, 400., true);
        assert_eq!(pull.step(TouchPhase::Cancelled, 0., true), Step::Moved);
        assert!(!pull.refreshing);
    }

    /// Advances `pull` frame by frame, 8 ms apart, until it rests, returning each height drawn.
    fn ease(pull: &mut Pull) -> Vec<f32> {
        let mut now = Instant::now();
        let mut heights = Vec::new();
        for _ in 0..200 {
            let moving = pull.advance(now);
            heights.push(pull.shown);
            if !moving {
                return heights;
            }
            now += Duration::from_millis(8);
        }
        panic!("the gap never came to rest: {heights:?}");
    }

    #[test]
    fn the_gap_follows_the_finger_then_eases_shut() {
        let mut pull = Pull::default();
        pull.step(TouchPhase::Started, 0., true);
        pull.step(TouchPhase::Moved, 80., true);
        pull.advance(Instant::now());
        assert_eq!(pull.shown, 40.);
        pull.step(TouchPhase::Ended, 0., true);
        let heights = ease(&mut pull);
        assert!(
            heights.len() > 3,
            "it eased over several frames: {heights:?}"
        );
        assert!(heights.windows(2).all(|w| w[1] <= w[0]), "{heights:?}");
        assert_eq!(heights.last(), Some(&0.));
    }

    /// Advances `pull` from `now` in 8 ms frames until its gap is `height`, returning the time.
    fn run_until(pull: &mut Pull, mut now: Instant, height: f32) -> Instant {
        for _ in 0..1000 {
            pull.advance(now);
            if (pull.shown - height).abs() < f32::EPSILON {
                return now;
            }
            now += Duration::from_millis(8);
        }
        panic!("the gap never reached {height}: {}", pull.shown);
    }

    #[test]
    fn a_refresh_sweeps_the_comet_then_shows_up_to_date_and_closes() {
        let mut pull = Pull::default();
        let start = Instant::now();
        pull.step(TouchPhase::Started, 0., true);
        pull.step(TouchPhase::Moved, 400., true);
        pull.advance(start);
        assert_eq!(pull.shown, STRETCH);
        assert!(matches!(pull.mark(start), Mark::Dots(r) if (r - 1.).abs() < f32::EPSILON));
        assert_eq!(pull.step(TouchPhase::Ended, 0., true), Step::Refresh);
        let loaded = run_until(&mut pull, start, LOADING);
        assert!(matches!(pull.mark(loaded), Mark::Comet(_)));
        assert!(pull.advance(loaded), "the comet keeps asking for frames");
        pull.settle(loaded);
        assert!(matches!(pull.mark(loaded), Mark::Done(ms) if ms.abs() < f32::EPSILON));
        let shut = run_until(&mut pull, loaded, 0.);
        assert!(
            shut >= loaded + DONE_SHOW + FADE + CLOSE,
            "up to date faded before the gap closed"
        );
        assert!(!pull.advance(shut), "nothing moves once the gap has shut");
        assert!(matches!(pull.mark(shut), Mark::Dots(r) if r.abs() < f32::EPSILON));
    }

    #[test]
    fn the_comet_lights_three_dots_its_head_brightest() {
        let levels: Vec<f32> = (0..DOTS).map(|i| lit(i, 4.5)).collect();
        assert_eq!(levels[4], 1.);
        assert!(levels[3] < levels[4] && levels[2] < levels[3] && levels[2] > 0.);
        assert_eq!(levels[1], 0.);
        assert_eq!(levels[5], 0.);
        assert_eq!(levels.iter().filter(|l| **l > 0.).count(), 3);
    }

    #[test]
    fn the_comet_crosses_the_row_each_sweep_and_starts_again() {
        assert_eq!(sweep(Duration::ZERO), 0.);
        let late = sweep(SWEEP.mul_f32(0.99));
        assert!(late > DOTS as f32, "the tail leaves the row: {late}");
        assert!(sweep(SWEEP.mul_f32(1.01)) < 1.);
    }

    #[test]
    fn the_disc_pops_past_its_size_and_settles() {
        let peak = (0..=100)
            .map(|i| ease_out_back(i as f32 / 100.))
            .fold(0., f32::max);
        assert!(peak > 1.05, "{peak}");
        assert!((ease_out_back(1.) - 1.).abs() < 1e-5);
        assert_eq!(progress(0., POP_MS), 0.);
        assert_eq!(progress(1000., POP_MS), 1.);
    }

    #[test]
    fn no_new_pull_starts_while_loading() {
        let mut pull = Pull::default();
        drag(&mut pull, true, &[200.]);
        assert_eq!(drag(&mut pull, true, &[200.]), Step::Ignored);
    }
}
