//! A swipe sideways on a first screen that moves the app's menu with the finger: rightward draws
//! it out, leftward on an open menu pushes it back, and letting go sends it open or shut.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::TouchPhase;

/// How far sideways a finger travels before the menu follows it, so a short nudge does not move
/// it.
const SLOP: f32 = 12.;
/// How far up or down a finger travels before its pan is taken for a scroll and left alone.
const GIVE_UP: f32 = 40.;
/// How much of its width the menu has to show when let go to stay open.
const COMMIT: f32 = 0.5;
/// How fast, in pixels a second, a finger has to be moving when let go to fling the menu its way
/// however far it was drawn.
const FLING: f32 = 300.;
/// How far back the steps that measure a finger's speed reach.
const SPEED_WINDOW: Duration = Duration::from_millis(100);
/// How long a finger holds still before it counts as stopped, so letting go flings nothing.
const STOPPED: Duration = Duration::from_millis(60);
const RECENT_STEP: Duration = Duration::from_millis(40);
/// The shortest span a finger's speed is measured over, about one frame.
const MIN_SPAN: Duration = Duration::from_millis(8);

/// What one step of a pan comes to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Step {
    /// Not the swipe's: the pan goes on to the page.
    Pass,
    /// The swipe has the pan: the menu stands `0` pixels out with the finger.
    Hold(f32),
    /// The finger let go: the menu goes open or shut, as it was moving at `speed` pixels a
    /// second, rightward positive.
    LetGo { open: bool, speed: f32 },
    /// The swipe's pan runs on after the finger let go: nothing to do, and the page keeps out.
    Swallow,
}

/// Where a pan stands.
#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    /// No pan under way.
    Idle,
    /// A pan from `start` that has not gone far enough any way to tell what it is, begun with
    /// the menu `base` pixels out.
    Watching { start: (f32, f32), base: f32 },
    /// A pan that went another way first.
    Elsewhere,
    /// A finger moves the menu: it stands `base` out, moved as far as the finger is from
    /// `from`, rightward out.
    Drawing { from: f32, base: f32, offset: f32 },
    /// The finger let go of a swipe; the rest of its pan, the fling, is the swipe's too.
    Coasting,
}

/// The swipe that moves the app's menu, across the steps of one pan and the next.
#[derive(Debug)]
pub(crate) struct DrawerSwipe {
    state: State,
    slop: f32,
    /// The finger's last steps across the window, for its speed when it lets go.
    steps: VecDeque<(Instant, f32)>,
}

impl Default for DrawerSwipe {
    fn default() -> Self {
        Self {
            state: State::Idle,
            slop: SLOP,
            steps: VecDeque::new(),
        }
    }
}

impl DrawerSwipe {
    pub(crate) fn set_slop(&mut self, slop: f32) {
        if slop.is_finite() {
            self.slop = slop.clamp(4., 32.);
        }
    }
    /// Whether a pan is moving the menu, or coasting after one did.
    #[cfg(test)]
    fn busy(&self) -> bool {
        matches!(self.state, State::Drawing { .. } | State::Coasting)
    }

    /// Takes one step of a touch pan at `now`: its `phase`, and where the `finger` is, `None`
    /// once it has let go. The menu stands `menu` out, and at most `reach`.
    ///
    /// A shut menu follows a pan rightward, an open one a pan leftward, and one caught on its way
    /// either. gpui locks a pan to whichever way it moved first and reports only that way's
    /// movement, so a swipe that starts a little steep would be told as a scroll. The swipe goes
    /// by where the finger really is instead, and takes a pan once it has gone sideways, a way
    /// the menu can move, at least as far as up or down.
    #[cfg(test)]
    pub(crate) fn pan(
        &mut self,
        phase: TouchPhase,
        finger: Option<(f32, f32)>,
        menu: f32,
        reach: f32,
        now: Instant,
    ) -> Step {
        self.pan_with_samples(phase, finger, &[], menu, reach, now)
    }

    pub(crate) fn pan_with_samples(
        &mut self,
        phase: TouchPhase,
        finger: Option<(f32, f32)>,
        samples: &[(Instant, (f32, f32))],
        menu: f32,
        reach: f32,
        now: Instant,
    ) -> Step {
        if phase == TouchPhase::Started {
            self.state = State::Idle;
        }
        let ended = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
        match self.state {
            State::Idle => {
                if let (Some(start), false) = (finger, ended) {
                    let base = menu.clamp(0., reach);
                    self.state = State::Watching { start, base };
                    self.steps.clear();
                    return self.watch(start, base, start, samples, reach, now);
                }
                Step::Pass
            }
            State::Watching { start, base } => {
                if let Some(at) = finger.filter(|_| !ended) {
                    self.watch(start, base, at, samples, reach, now)
                } else {
                    self.state = State::Idle;
                    Step::Pass
                }
            }
            State::Elsewhere => {
                if ended {
                    self.state = State::Idle;
                }
                Step::Pass
            }
            State::Drawing { from, base, offset } => {
                if let Some((x, _)) = finger.filter(|_| !ended) {
                    if samples.is_empty() {
                        self.push(now, x);
                    } else {
                        for &(at, (sx, _)) in samples {
                            self.push(at, sx);
                        }
                    }
                    let offset = (base + x - from).clamp(0., reach);
                    self.state = State::Drawing { from, base, offset };
                    return Step::Hold(offset);
                }
                for &(at, (sx, _)) in samples {
                    self.push(at, sx);
                }
                let speed = self.speed(now);
                let open = if speed.abs() >= FLING {
                    speed > 0.
                } else {
                    offset >= reach * COMMIT
                };
                self.state = if ended { State::Idle } else { State::Coasting };
                Step::LetGo { open, speed }
            }
            State::Coasting => {
                if ended {
                    self.state = State::Idle;
                }
                Step::Swallow
            }
        }
    }

    /// Looks at a pan from `start`, begun with the menu `base` out, with the finger now `at`,
    /// and starts moving the menu once the finger has gone far enough a way the menu can go, and
    /// further than up or down.
    fn watch(
        &mut self,
        start: (f32, f32),
        base: f32,
        at: (f32, f32),
        samples: &[(Instant, (f32, f32))],
        reach: f32,
        now: Instant,
    ) -> Step {
        let along = at.0 - start.0;
        let upright = (at.1 - start.1).abs();
        let slop = self.slop;
        let outward = along >= slop && base < reach;
        let inward = along <= -slop && base > 0.;
        if (outward || inward) && along.abs() >= upright {
            let from = start.0 + slop.copysign(along);
            let offset = (base + at.0 - from).clamp(0., reach);
            self.state = State::Drawing { from, base, offset };
            if samples.is_empty() {
                self.push(now, at.0);
            } else {
                for &(sample_at, (sx, _)) in samples {
                    self.push(sample_at, sx);
                }
            }
            Step::Hold(offset)
        } else if along.abs() >= slop || upright >= GIVE_UP {
            self.state = State::Elsewhere;
            Step::Pass
        } else {
            Step::Pass
        }
    }

    /// Notes the finger at `x` at `now`, forgetting steps too old to count toward its speed.
    fn push(&mut self, now: Instant, x: f32) {
        while self
            .steps
            .front()
            .is_some_and(|&(at, _)| now.saturating_duration_since(at) > SPEED_WINDOW)
        {
            self.steps.pop_front();
        }
        self.steps.push_back((now, x));
    }

    /// How fast the finger was moving at `now`, in pixels a second, rightward positive: none once
    /// it has held still a while.
    fn speed(&self, now: Instant) -> f32 {
        let (Some(&(first, from)), Some(&(last, to))) = (self.steps.front(), self.steps.back())
        else {
            return 0.;
        };
        if now.saturating_duration_since(last) > STOPPED {
            return 0.;
        }
        let count = self.steps.len();
        if count < 2 {
            return 0.;
        }
        if let Some(&(prev_at, prev_x)) = self.steps.get(count - 2) {
            let last_dt = last.saturating_duration_since(prev_at);
            if last_dt > RECENT_STEP {
                return (to - prev_x) / last_dt.as_secs_f32();
            }
        }
        let span = last.saturating_duration_since(first);
        if span < MIN_SPAN {
            return (to - from) / MIN_SPAN.as_secs_f32();
        }
        let n = count as f64;
        let mut sum_t = 0.0_f64;
        let mut sum_x = 0.0_f64;
        for &(at, x) in &self.steps {
            sum_t += -last.saturating_duration_since(at).as_secs_f64();
            sum_x += f64::from(x);
        }
        let mean_t = sum_t / n;
        let mean_x = sum_x / n;
        let mut cov = 0.0_f64;
        let mut var = 0.0_f64;
        for &(at, x) in &self.steps {
            let dt = -last.saturating_duration_since(at).as_secs_f64() - mean_t;
            let dx = f64::from(x) - mean_x;
            cov += dt * dx;
            var += dt * dt;
        }
        if var <= 1e-12 {
            return (to - from) / span.as_secs_f32();
        }
        (cov / var) as f32
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::TouchPhase;

    use super::{DrawerSwipe, Step};

    const REACH: f32 = 340.;

    /// A pan whose finger steps through `path` along the window, 16ms apart, from `(100, 500)`.
    /// What the last step came to, and when it was.
    fn drag(swipe: &mut DrawerSwipe, path: &[(f32, f32)], start: Instant) -> (Step, Instant) {
        drag_from(swipe, 0., path, start)
    }

    /// As [`drag`], with the menu `menu` out when the pan begins.
    fn drag_from(
        swipe: &mut DrawerSwipe,
        menu: f32,
        path: &[(f32, f32)],
        start: Instant,
    ) -> (Step, Instant) {
        let mut step = Step::Pass;
        let mut now = start;
        for (i, &(dx, dy)) in path.iter().enumerate() {
            let phase = if i == 0 {
                TouchPhase::Started
            } else {
                TouchPhase::Moved
            };
            step = swipe.pan(phase, Some((100. + dx, 500. + dy)), menu, REACH, now);
            now += Duration::from_millis(16);
        }
        (step, now)
    }

    #[test]
    fn a_swipe_rightward_draws_the_menu_out_with_the_finger() {
        let mut swipe = DrawerSwipe::default();
        let (step, _) = drag(&mut swipe, &[(0., 0.), (8., 0.)], Instant::now());
        assert_eq!(step, Step::Pass);
        let (step, _) = drag(
            &mut swipe,
            &[(0., 0.), (60., 10.), (112., 20.)],
            Instant::now(),
        );
        assert_eq!(step, Step::Hold(100.));
        assert!(swipe.busy());
    }

    #[test]
    fn the_menu_stops_at_its_width() {
        let mut swipe = DrawerSwipe::default();
        let (step, _) = drag(
            &mut swipe,
            &[(0., 0.), (50., 0.), (900., 0.)],
            Instant::now(),
        );
        assert_eq!(step, Step::Hold(REACH));
    }

    #[test]
    fn a_pan_up_down_or_leftward_never_moves_the_menu() {
        for path in [
            [(0., 0.), (5., 60.), (60., 120.)],
            [(0., 0.), (-20., 0.), (60., 0.)],
            [(0., 0.), (20., 30.), (40., 90.)],
        ] {
            let mut swipe = DrawerSwipe::default();
            let (step, _) = drag(&mut swipe, &path, Instant::now());
            assert_eq!(step, Step::Pass, "{path:?}");
        }
    }

    #[test]
    fn a_slow_let_go_past_half_opens_and_short_of_it_shuts() {
        for (x, open) in [(250., true), (100., false)] {
            let mut swipe = DrawerSwipe::default();
            let (_, now) = drag(&mut swipe, &[(0., 0.), (x, 0.)], Instant::now());
            // The finger rests before it lets go, so it flings nothing.
            let step = swipe.pan(
                TouchPhase::Moved,
                None,
                0.,
                REACH,
                now + Duration::from_millis(200),
            );
            assert_eq!(step, Step::LetGo { open, speed: 0. });
        }
    }

    #[test]
    fn a_flick_opens_from_a_short_swipe_and_a_flick_back_shuts_a_long_one() {
        let mut swipe = DrawerSwipe::default();
        let (_, now) = drag(
            &mut swipe,
            &[(0., 0.), (30., 0.), (60., 0.)],
            Instant::now(),
        );
        assert!(matches!(
            swipe.pan(TouchPhase::Moved, None, 0., REACH, now),
            Step::LetGo { open: true, .. }
        ));
        let mut swipe = DrawerSwipe::default();
        let path = [(0., 0.), (300., 0.), (280., 0.), (240., 0.)];
        let (_, now) = drag(&mut swipe, &path, Instant::now());
        assert!(matches!(
            swipe.pan(TouchPhase::Moved, None, 0., REACH, now),
            Step::LetGo { open: false, .. }
        ));
    }

    #[test]
    fn the_fling_after_a_swipe_is_the_swipes_and_a_new_pan_after_it_is_free() {
        let mut swipe = DrawerSwipe::default();
        let (_, now) = drag(&mut swipe, &[(0., 0.), (200., 0.)], Instant::now());
        assert!(matches!(
            swipe.pan(TouchPhase::Moved, None, 0., REACH, now),
            Step::LetGo { .. }
        ));
        assert_eq!(
            swipe.pan(TouchPhase::Moved, None, 0., REACH, now),
            Step::Swallow
        );
        assert_eq!(
            swipe.pan(TouchPhase::Ended, None, 0., REACH, now),
            Step::Swallow
        );
        assert!(!swipe.busy());
        let (step, _) = drag(&mut swipe, &[(0., 0.), (0., 80.)], now);
        assert_eq!(step, Step::Pass);
    }

    #[test]
    fn an_end_without_a_finger_report_lets_go_too() {
        let mut swipe = DrawerSwipe::default();
        let (_, now) = drag(&mut swipe, &[(0., 0.), (250., 0.)], Instant::now());
        let step = swipe.pan(TouchPhase::Ended, Some((350., 500.)), 0., REACH, now);
        assert!(matches!(step, Step::LetGo { open: true, .. }));
        assert!(!swipe.busy());
    }
    #[test]
    fn a_swipe_leftward_pushes_an_open_menu_back_with_the_finger() {
        let mut swipe = DrawerSwipe::default();
        let (step, now) = drag_from(
            &mut swipe,
            REACH,
            &[(0., 0.), (-60., 10.), (-112., 20.)],
            Instant::now(),
        );
        assert_eq!(step, Step::Hold(REACH - 100.));
        let (step, _) = drag_from(&mut swipe, REACH, &[(0., 0.), (-60., 0.), (-900., 0.)], now);
        assert_eq!(step, Step::Hold(0.));
    }

    #[test]
    fn an_open_menu_shuts_when_let_go_short_of_half_or_flicked_left() {
        let mut swipe = DrawerSwipe::default();
        let (_, now) = drag_from(&mut swipe, REACH, &[(0., 0.), (-250., 0.)], Instant::now());
        let step = swipe.pan(
            TouchPhase::Moved,
            None,
            0.,
            REACH,
            now + Duration::from_millis(200),
        );
        assert_eq!(
            step,
            Step::LetGo {
                open: false,
                speed: 0.
            }
        );
        let mut swipe = DrawerSwipe::default();
        let (_, now) = drag_from(
            &mut swipe,
            REACH,
            &[(0., 0.), (-30., 0.), (-60., 0.)],
            Instant::now(),
        );
        assert!(matches!(
            swipe.pan(TouchPhase::Moved, None, 0., REACH, now),
            Step::LetGo { open: false, .. }
        ));
    }

    #[test]
    fn a_shut_menu_ignores_a_leftward_pan_and_an_open_one_a_rightward_pan() {
        let mut swipe = DrawerSwipe::default();
        let (step, _) = drag_from(
            &mut swipe,
            0.,
            &[(0., 0.), (-60., 0.), (-120., 0.)],
            Instant::now(),
        );
        assert_eq!(step, Step::Pass);
        let mut swipe = DrawerSwipe::default();
        let (step, _) = drag_from(
            &mut swipe,
            REACH,
            &[(0., 0.), (60., 0.), (120., 0.)],
            Instant::now(),
        );
        assert_eq!(step, Step::Pass);
    }

    #[test]
    fn a_menu_caught_on_its_way_follows_the_finger_either_way() {
        for (dx, offset) in [(112., 300.), (-112., 100.)] {
            let mut swipe = DrawerSwipe::default();
            let (step, _) = drag_from(&mut swipe, 200., &[(0., 0.), (dx, 0.)], Instant::now());
            assert_eq!(step, Step::Hold(offset), "{dx}");
        }
    }

    #[test]
    fn ols_velocity_tracks_steady_motion_and_recent_flick_after_pause() {
        let mut swipe = DrawerSwipe::default();
        let start = Instant::now();
        let mut now = start;
        let _ = swipe.pan(TouchPhase::Started, Some((100., 500.)), 0., REACH, now);
        now += Duration::from_millis(8);
        let _ = swipe.pan(TouchPhase::Moved, Some((120., 500.)), 0., REACH, now);
        for step in 1..=5 {
            now += Duration::from_millis(8);
            let x = 120. + 8. * step as f32;
            let _ = swipe.pan(TouchPhase::Moved, Some((x, 500.)), 0., REACH, now);
        }
        let result = swipe.pan(TouchPhase::Ended, None, 0., REACH, now);
        match result {
            Step::LetGo { open, speed } => {
                assert!(open);
                assert!(
                    (speed - 1000.).abs() < 1.,
                    "expected ~1000 px/s, got {speed}"
                );
            }
            other => panic!("expected LetGo, got {other:?}"),
        }

        let mut paused = DrawerSwipe::default();
        let start = Instant::now();
        let _ = paused.pan(TouchPhase::Started, Some((100., 500.)), 0., REACH, start);
        let t1 = start + Duration::from_millis(16);
        let _ = paused.pan(TouchPhase::Moved, Some((140., 500.)), 0., REACH, t1);
        let t2 = t1 + Duration::from_millis(50);
        let _ = paused.pan(TouchPhase::Moved, Some((165., 500.)), 0., REACH, t2);
        let result = paused.pan(TouchPhase::Ended, None, 0., REACH, t2);
        match result {
            Step::LetGo { open, speed } => {
                assert!(open);
                assert!((speed - 500.).abs() < 1., "expected ~500 px/s, got {speed}");
            }
            other => panic!("expected LetGo, got {other:?}"),
        }
    }

    #[test]
    fn subframe_samples_drive_ols_velocity_without_vsync_distortion() {
        let mut swipe = DrawerSwipe::default();
        let t0 = Instant::now();
        let _ = swipe.pan_with_samples(
            TouchPhase::Started,
            Some((100., 500.)),
            &[(t0, (100., 500.))],
            0.,
            REACH,
            t0,
        );
        let batch = [
            (t0 + Duration::from_millis(4), (108., 500.)),
            (t0 + Duration::from_millis(8), (116., 500.)),
            (t0 + Duration::from_millis(12), (124., 500.)),
            (t0 + Duration::from_millis(16), (132., 500.)),
        ];
        let step = swipe.pan_with_samples(
            TouchPhase::Moved,
            Some((132., 500.)),
            &batch,
            0.,
            REACH,
            t0 + Duration::from_millis(20),
        );
        assert_eq!(step, Step::Hold(20.));
        let result = swipe.pan_with_samples(
            TouchPhase::Ended,
            None,
            &[],
            0.,
            REACH,
            t0 + Duration::from_millis(20),
        );
        match result {
            Step::LetGo { open, speed } => {
                assert!(open);
                assert!(
                    (speed - 2000.).abs() < 1.,
                    "expected ~2000 px/s from 4ms sub-frame steps, got {speed}"
                );
            }
            other => panic!("expected LetGo, got {other:?}"),
        }
    }

    #[test]
    fn custom_slop_calibrates_recognition_threshold() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(16);

        let mut tight = DrawerSwipe::default();
        tight.set_slop(8.);
        let _ = tight.pan(TouchPhase::Started, Some((100., 500.)), 0., REACH, t0);
        assert_eq!(
            tight.pan(TouchPhase::Moved, Some((109., 500.)), 0., REACH, t1),
            Step::Hold(1.)
        );

        let mut wide = DrawerSwipe::default();
        wide.set_slop(20.);
        let _ = wide.pan(TouchPhase::Started, Some((100., 500.)), 0., REACH, t0);
        assert_eq!(
            wide.pan(TouchPhase::Moved, Some((115., 500.)), 0., REACH, t1),
            Step::Pass
        );
        assert_eq!(
            wide.pan(
                TouchPhase::Moved,
                Some((124., 500.)),
                0.,
                REACH,
                t1 + Duration::from_millis(16)
            ),
            Step::Hold(4.)
        );
    }
}
