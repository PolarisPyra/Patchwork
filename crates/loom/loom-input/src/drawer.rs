//! A swipe sideways on a first screen that moves the app's menu with the finger: rightward draws
//! it out, leftward on an open menu pushes it back, and letting go sends it open or shut.

// Rust guideline compliant 2026-10-09

use std::time::{Duration, Instant};

use loom_motion::drag::VelocityTracker;
use loom_motion::pager::Pager;

use crate::TouchPhase;

/// How far sideways a finger travels before the menu follows it, so a short nudge does not move
/// it, where the platform gives no touch slop of its own.
const SLOP: f32 = 12.;

/// What one step of a pan comes to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Not the swipe's: the pan goes on to the page.
    Pass,
    /// The swipe has the pan: the menu stands `0` pixels out with the finger.
    Hold(f32),
    /// The finger let go: the menu goes open or shut, as it was moving at `speed` dp a second,
    /// rightward positive, within 8000.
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
///
/// Letting go decides like a two-page pager: at up to 50 dp a second the menu goes to whichever
/// of open or shut is nearer; faster, it goes the way the fling would carry it.
#[derive(Debug)]
pub struct DrawerSwipe {
    state: State,
    slop: f32,
    /// When the pan that is moving the menu began, the zero of `speed`'s clock.
    since: Instant,
    /// The finger's steps across the window, for its speed when it lets go.
    speed: VelocityTracker,
    /// When the newest step the platform timed was taken, the clock its speed is read on when
    /// the finger lets go, so a late frame does not read a flick as a rest.
    newest: Option<Instant>,
}

impl Default for DrawerSwipe {
    fn default() -> Self {
        Self {
            state: State::Idle,
            slop: SLOP,
            since: Instant::now(),
            speed: VelocityTracker::default(),
            newest: None,
        }
    }
}

impl DrawerSwipe {
    pub fn set_slop(&mut self, slop: f32) {
        if slop.is_finite() {
            self.slop = slop.clamp(4., 32.);
        }
    }

    pub fn pan_with_samples(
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
                    return match self.watch(start, base, start, samples, reach, now) {
                        Step::Swallow => Step::Pass,
                        step => step,
                    };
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
                        self.push_samples(samples);
                    }
                    let offset = (base + x - from).clamp(0., reach);
                    self.state = State::Drawing { from, base, offset };
                    return Step::Hold(offset);
                }
                self.push_samples(samples);
                let released = self.newest.unwrap_or(now);
                let pager = Pager::new(reach, 2);
                let speed = pager.clamp_velocity(self.speed.velocity_at(self.clock(released)));
                let open = pager.target_page(0, offset, speed) == 1;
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
    /// and starts moving the menu once the finger has gone further than the slop a way the menu
    /// can go, and further than up or down. A pan that goes further than the slop another way
    /// first is left alone.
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
        let sideways = along.abs() > slop && along.abs() > upright;
        let outward = along > 0. && base < reach;
        let inward = along < 0. && base > 0.;
        if sideways && (outward || inward) {
            let from = start.0 + slop.copysign(along);
            let offset = (base + at.0 - from).clamp(0., reach);
            self.state = State::Drawing { from, base, offset };
            self.since = samples.first().map_or(now, |&(first, _)| first.min(now));
            self.speed.reset();
            self.newest = None;
            if samples.is_empty() {
                self.push(now, at.0);
            } else {
                self.push_samples(samples);
            }
            Step::Hold(offset)
        } else if sideways || (upright > slop && upright > along.abs()) {
            self.state = State::Elsewhere;
            Step::Pass
        } else if base > 0. {
            Step::Swallow
        } else {
            Step::Pass
        }
    }

    /// Notes the finger at `x` at `now`.
    fn push(&mut self, now: Instant, x: f32) {
        self.speed.add(self.clock(now), x);
    }

    /// Notes each of the finger's `samples`, timed by the platform.
    fn push_samples(&mut self, samples: &[(Instant, (f32, f32))]) {
        for &(at, (x, _)) in samples {
            self.push(at, x);
            self.newest = Some(self.newest.map_or(at, |newest| newest.max(at)));
        }
    }

    /// `now` on the speed's clock, which starts when the menu began to move.
    fn clock(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.since)
    }
}
