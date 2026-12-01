//! A swipe rightward on a first screen that draws the app's menu out with the finger, and lets it
//! go open or shut.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::TouchPhase;

/// How far rightward a finger travels before the menu follows it, so a short nudge does not move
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
    /// A pan from `start` that has not gone far enough any way to tell what it is.
    Watching { start: (f32, f32) },
    /// A pan that went another way first.
    Elsewhere,
    /// A finger draws the menu out: it stands as far out as the finger is past `from`.
    Drawing { from: f32, offset: f32 },
    /// The finger let go of a swipe; the rest of its pan, the fling, is the swipe's too.
    Coasting,
}

/// The swipe that draws the app's menu out, across the steps of one pan and the next.
#[derive(Debug)]
pub(crate) struct DrawerSwipe {
    state: State,
    /// The finger's last steps across the window, for its speed when it lets go.
    steps: VecDeque<(Instant, f32)>,
}

impl Default for DrawerSwipe {
    fn default() -> Self {
        Self {
            state: State::Idle,
            steps: VecDeque::new(),
        }
    }
}

impl DrawerSwipe {
    /// Whether a pan is drawing the menu out, or coasting after one did.
    pub(crate) fn busy(&self) -> bool {
        matches!(self.state, State::Drawing { .. } | State::Coasting)
    }

    /// Takes one step of a touch pan at `now`: its `phase`, and where the `finger` is, `None`
    /// once it has let go. The menu stands at most `reach` out.
    ///
    /// gpui locks a pan to whichever way it moved first and reports only that way's movement, so
    /// a swipe that starts a little steep would be told as a scroll. The swipe goes by where the
    /// finger really is instead, and takes a pan once it has gone rightward at least as far as up
    /// or down.
    pub(crate) fn pan(
        &mut self,
        phase: TouchPhase,
        finger: Option<(f32, f32)>,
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
                    self.state = State::Watching { start };
                    self.steps.clear();
                    return self.watch(start, start, reach, now);
                }
                Step::Pass
            }
            State::Watching { start } => {
                if let Some(at) = finger.filter(|_| !ended) {
                    self.watch(start, at, reach, now)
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
            State::Drawing { from, offset } => {
                if let Some((x, _)) = finger.filter(|_| !ended) {
                    self.push(now, x);
                    let offset = (x - from).clamp(0., reach);
                    self.state = State::Drawing { from, offset };
                    return Step::Hold(offset);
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

    /// Looks at a pan from `start` with the finger now `at`, and starts drawing the menu once the
    /// finger has gone rightward far enough, and further than up or down.
    fn watch(&mut self, start: (f32, f32), at: (f32, f32), reach: f32, now: Instant) -> Step {
        let along = at.0 - start.0;
        let upright = (at.1 - start.1).abs();
        if along >= SLOP && along >= upright {
            let from = start.0 + SLOP;
            let offset = (at.0 - from).clamp(0., reach);
            self.state = State::Drawing { from, offset };
            self.push(now, at.0);
            Step::Hold(offset)
        } else if along <= -SLOP || upright >= GIVE_UP {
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
        let span = last.saturating_duration_since(first).max(MIN_SPAN);
        (to - from) / span.as_secs_f32()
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
        let mut step = Step::Pass;
        let mut now = start;
        for (i, &(dx, dy)) in path.iter().enumerate() {
            let phase = if i == 0 {
                TouchPhase::Started
            } else {
                TouchPhase::Moved
            };
            step = swipe.pan(phase, Some((100. + dx, 500. + dy)), REACH, now);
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
            swipe.pan(TouchPhase::Moved, None, REACH, now),
            Step::LetGo { open: true, .. }
        ));
        let mut swipe = DrawerSwipe::default();
        let path = [(0., 0.), (300., 0.), (280., 0.), (240., 0.)];
        let (_, now) = drag(&mut swipe, &path, Instant::now());
        assert!(matches!(
            swipe.pan(TouchPhase::Moved, None, REACH, now),
            Step::LetGo { open: false, .. }
        ));
    }

    #[test]
    fn the_fling_after_a_swipe_is_the_swipes_and_a_new_pan_after_it_is_free() {
        let mut swipe = DrawerSwipe::default();
        let (_, now) = drag(&mut swipe, &[(0., 0.), (200., 0.)], Instant::now());
        assert!(matches!(
            swipe.pan(TouchPhase::Moved, None, REACH, now),
            Step::LetGo { .. }
        ));
        assert_eq!(
            swipe.pan(TouchPhase::Moved, None, REACH, now),
            Step::Swallow
        );
        assert_eq!(
            swipe.pan(TouchPhase::Ended, None, REACH, now),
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
        let step = swipe.pan(TouchPhase::Ended, Some((350., 500.)), REACH, now);
        assert!(matches!(step, Step::LetGo { open: true, .. }));
        assert!(!swipe.busy());
    }
}
