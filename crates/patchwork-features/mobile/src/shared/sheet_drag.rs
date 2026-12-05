//! Dragging a bottom sheet down to put it away. The sheet stays under the finger, and on letting
//! go a spring carries it home or off the bottom edge, starting at the finger's speed. A finger
//! can catch the sheet while it moves, and the same spring brings it up when it opens.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, DispatchPhase, IntoElement, Pixels, ScrollEvent, ScrollHandle, ScrollSource,
    Styled as _, TouchPhase, Window, canvas,
};
use loom_motion::drag::VelocityTracker;
use loom_motion::spring::{Spring, SpringState};

/// The share of the sheet's height that, pulled past, puts it away on letting go.
const DISMISS_SHARE: f32 = 0.3;
/// The downward speed, in pixels a second, that puts the sheet away however short the pull.
const FLICK: f32 = 900.;
/// The upward speed that keeps a far pulled sheet up.
const KEEP: f32 = 300.;
/// The fastest the spring starts, in pixels a second.
const MAX_SPEED: f32 = 8000.;
/// The response, in seconds, of the spring that brings the sheet home.
const HOME: f32 = 0.34;
/// The response of the spring that carries the sheet off.
const LEAVE: f32 = 0.3;
/// How far past the bottom edge, as a share of its height, the leaving spring aims.
const OVERSHOOT: f32 = 0.25;
/// Within this many pixels of home and slower than [`REST_SPEED`] the sheet is home.
const REST: f32 = 0.5;
/// The speed, in pixels a second, below which a sheet near home stops.
const REST_SPEED: f32 = 24.;
/// The shortest time the spring steps, so two draws close together do not run it twice.
const MIN_STEP: Duration = Duration::from_millis(4);

/// Redraws the sheet as a drag moves it.
pub(crate) type Redraw = Rc<dyn Fn(&mut Window, &mut App)>;

/// Where a drag stands.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Phase {
    /// The sheet rests at home with no finger on it.
    #[default]
    Idle,
    /// A finger down at `start`, not yet moved past the touch slop.
    Watching {
        start: (f32, f32),
        trail: (f32, f32),
        in_list: bool,
    },
    /// The finger moved some other way, so the gesture is the list's or the tiles'.
    Ignored,
    /// The sheet follows the finger, `offset` pixels below home.
    Dragging { offset: f32 },
    /// A spring moves the sheet home, or off the bottom edge when `leaving`.
    Springing {
        spring: SpringState,
        leaving: bool,
        stepped: Instant,
    },
    /// The sheet slid off and waits to be put away.
    Gone,
}

/// What the sheet's offset is this frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Frame {
    /// `offset` pixels below home, still moving when `moving`.
    At { offset: f32, moving: bool },
    /// Off the bottom edge; the sheet should be put away.
    Gone,
}

/// Whether a drag let go `offset` pixels down a sheet `height` tall, moving down at `speed`
/// pixels a second, puts the sheet away.
#[must_use]
pub(crate) fn dismisses(offset: f32, speed: f32, height: f32) -> bool {
    offset > 0. && (speed > FLICK || (offset > height * DISMISS_SHARE && speed > -KEEP))
}

#[derive(Debug)]
struct State {
    phase: Phase,
    tracker: VelocityTracker,
    began: Instant,
    finger: f32,
    height: f32,
    clear: f32,
    tallest: f32,
    pace: f32,
}

impl Default for State {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            tracker: VelocityTracker::default(),
            began: Instant::now(),
            finger: 0.,
            height: 0.,
            clear: 0.,
            tallest: 0.,
            pace: 1.,
        }
    }
}

impl State {
    fn spring(&self, leaving: bool) -> Spring {
        let response = if leaving { LEAVE } else { HOME };
        Spring::from_response(response * self.pace.max(0.01), 1.)
    }

    fn offset(&self) -> f32 {
        match self.phase {
            Phase::Dragging { offset } => offset,
            Phase::Springing { spring, .. } => spring.value.max(0.),
            Phase::Gone => self.clear,
            Phase::Idle | Phase::Watching { .. } | Phase::Ignored => 0.,
        }
    }

    fn spring_to(&mut self, from: f32, speed: f32, leaving: bool, now: Instant) {
        let target = if leaving {
            self.clear + self.height * OVERSHOOT
        } else {
            0.
        };
        self.phase = Phase::Springing {
            spring: SpringState {
                value: from,
                velocity: speed.clamp(-MAX_SPEED, MAX_SPEED),
                target,
            },
            leaving,
            stepped: now,
        };
    }

    fn release(&mut self, offset: f32, speed: f32, now: Instant) {
        let leaving = dismisses(offset, speed, self.height);
        if leaving && (self.pace <= 0. || self.height <= 0.) {
            self.phase = Phase::Gone;
        } else if !leaving && (offset <= 0. || self.pace <= 0.) {
            self.phase = Phase::Idle;
        } else {
            self.spring_to(offset, speed, leaving, now);
        }
    }

    fn measure(&mut self, height: f32, top: f32, screen: f32) {
        self.height = height;
        self.clear = (screen - (top - self.offset())).max(height);
        self.tallest = self.tallest.max(height);
    }

    fn mark(&mut self, now: Instant) -> Duration {
        now.saturating_duration_since(self.began)
    }
}

/// The drag state of one bottom sheet, shared with the listener that moves it.
#[derive(Debug, Clone, Default)]
pub(crate) struct SheetDrag {
    state: Rc<RefCell<State>>,
}

impl SheetDrag {
    /// The sheet's height when it last drew.
    #[must_use]
    pub(crate) fn height(&self) -> f32 {
        self.state.borrow().height
    }

    /// The tallest the sheet has drawn since it opened, which it keeps so it does not shrink as
    /// its rows change.
    #[must_use]
    pub(crate) fn tallest(&self) -> f32 {
        self.state.borrow().tallest
    }

    /// Follows the system's animation scale: springs run `pace` times as long, and not at all
    /// at 0.
    pub(crate) fn set_pace(&self, pace: f32) {
        self.state.borrow_mut().pace = pace;
    }

    /// Puts the sheet at home, as a new one opens.
    pub(crate) fn reset(&self) {
        let mut state = self.state.borrow_mut();
        state.phase = Phase::Idle;
        state.tallest = 0.;
    }

    /// Opens a new sheet, rising from `from` pixels below home.
    pub(crate) fn open(&self, from: f32, now: Instant) {
        let mut state = self.state.borrow_mut();
        state.tallest = 0.;
        if state.pace <= 0. || from <= 0. {
            state.phase = Phase::Idle;
        } else {
            state.spring_to(from, 0., false, now);
        }
    }

    /// Sends the sheet off the bottom edge from wherever it is. False when it cannot move, so
    /// should be put away at once.
    pub(crate) fn dismiss(&self, now: Instant) -> bool {
        let mut state = self.state.borrow_mut();
        match state.phase {
            Phase::Gone | Phase::Springing { leaving: true, .. } => true,
            _ if state.pace <= 0. || state.height <= 0. => false,
            Phase::Springing { spring, .. } => {
                state.spring_to(spring.value, spring.velocity, true, now);
                true
            }
            _ => {
                let from = state.offset();
                state.spring_to(from, 0., true, now);
                true
            }
        }
    }

    /// The sheet's offset at `now`, stepping its spring.
    pub(crate) fn frame(&self, now: Instant) -> Frame {
        let mut state = self.state.borrow_mut();
        let Phase::Springing {
            mut spring,
            leaving,
            stepped,
        } = state.phase
        else {
            return match state.phase {
                Phase::Gone => Frame::Gone,
                _ => Frame::At {
                    offset: state.offset(),
                    moving: false,
                },
            };
        };
        let mut stepped = stepped;
        let dt = now.saturating_duration_since(stepped);
        if dt >= MIN_STEP {
            spring.step(&state.spring(leaving), dt.as_secs_f32());
            stepped = now;
        }
        if leaving {
            if spring.value >= state.clear {
                state.phase = Phase::Gone;
                return Frame::Gone;
            }
        } else if spring.value <= 0.
            || (spring.value.abs() < REST && spring.velocity.abs() < REST_SPEED)
        {
            state.phase = Phase::Idle;
            return Frame::At {
                offset: 0.,
                moving: false,
            };
        }
        state.phase = Phase::Springing {
            spring,
            leaving,
            stepped,
        };
        Frame::At {
            offset: spring.value.max(0.),
            moving: true,
        }
    }

    /// Listens for a finger dragging the sheet it fills. A drag that starts in `list` only moves
    /// the sheet while the list is at its top. `changed` redraws the sheet.
    pub(crate) fn listener(&self, list: Option<ScrollHandle>, changed: Redraw) -> impl IntoElement {
        let state = Rc::clone(&self.state);
        canvas(
            |_, _, _| {},
            move |bounds: Bounds<Pixels>, (), window, _| {
                state.borrow_mut().measure(
                    f32::from(bounds.size.height),
                    f32::from(bounds.origin.y),
                    f32::from(window.viewport_size().height),
                );
                let state = Rc::clone(&state);
                let list = list.clone();
                let changed = Rc::clone(&changed);
                window.on_mouse_event(move |event: &ScrollEvent, dispatch, window, cx| {
                    if dispatch != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    let delta = event.delta.pixel_delta(gpui::px(1.));
                    let step = (f32::from(delta.x), f32::from(delta.y));
                    let now = Instant::now();
                    let mut guard = state.borrow_mut();
                    let state = &mut *guard;
                    if event.touch_phase == TouchPhase::Started {
                        let inside = bounds.contains(&event.position);
                        match state.phase {
                            Phase::Gone => return,
                            Phase::Springing { .. } if !inside => return,
                            Phase::Springing { .. } => {
                                let offset = state.offset();
                                state.phase = Phase::Dragging { offset };
                                cx.stop_propagation();
                            }
                            _ if !inside => {
                                state.phase = Phase::Ignored;
                                return;
                            }
                            _ => {
                                let at = (f32::from(event.position.x), f32::from(event.position.y));
                                let in_list = list
                                    .as_ref()
                                    .is_some_and(|list| list.bounds().contains(&event.position));
                                state.phase = Phase::Watching {
                                    start: at,
                                    trail: (at.0 + step.0, at.1 + step.1),
                                    in_list,
                                };
                            }
                        }
                        state.began = now;
                        state.finger = f32::from(event.position.y) + step.1;
                        state.tracker.reset();
                        state.tracker.add(Duration::ZERO, state.finger);
                        return;
                    }
                    state.finger += step.1;
                    let mark = state.mark(now);
                    let finger = state.finger;
                    state.tracker.add(mark, finger);
                    match state.phase {
                        Phase::Watching {
                            start,
                            trail,
                            in_list,
                        } => {
                            if matches!(
                                event.touch_phase,
                                TouchPhase::Ended | TouchPhase::Cancelled
                            ) {
                                state.phase = Phase::Idle;
                                return;
                            }
                            let trail = (trail.0 + step.0, trail.1 + step.1);
                            let dx = trail.0 - start.0;
                            let dy = trail.1 - start.1;
                            let slop = crate::shared::touch_slop(cx);
                            if dx.abs() > slop && dx.abs() >= dy.abs() || dy < -slop {
                                state.phase = Phase::Ignored;
                                return;
                            }
                            if dy <= slop {
                                state.phase = Phase::Watching {
                                    start,
                                    trail,
                                    in_list,
                                };
                                return;
                            }
                            let at_top = list
                                .as_ref()
                                .is_none_or(|list| f32::from(list.offset().y) >= -0.5);
                            if in_list && !at_top {
                                state.phase = Phase::Ignored;
                                return;
                            }
                            cx.stop_propagation();
                            state.phase = Phase::Dragging { offset: dy - slop };
                        }
                        Phase::Dragging { offset } => {
                            cx.stop_propagation();
                            let offset = (offset + step.1).max(0.);
                            match event.touch_phase {
                                TouchPhase::Started | TouchPhase::Moved => {
                                    state.phase = Phase::Dragging { offset };
                                }
                                TouchPhase::Ended => {
                                    let speed = state.tracker.velocity_at(mark);
                                    state.release(offset, speed, now);
                                    drop(guard);
                                    crate::shared::absorb_fling(cx);
                                    changed(window, cx);
                                    return;
                                }
                                TouchPhase::Cancelled => state.release(offset, 0., now),
                            }
                        }
                        Phase::Ignored | Phase::Idle | Phase::Springing { .. } | Phase::Gone => {
                            return;
                        }
                    }
                    drop(guard);
                    changed(window, cx);
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(height: f32) -> SheetDrag {
        let drag = SheetDrag::default();
        drag.state
            .borrow_mut()
            .measure(height, 1000. - height, 1000.);
        drag
    }

    fn run(drag: &SheetDrag, start: Instant, hz: u32, limit: Duration) -> (Vec<f32>, Duration) {
        let frame = Duration::from_secs(1) / hz;
        let mut seen = Vec::new();
        let mut now = start;
        while now - start < limit {
            now += frame;
            match drag.frame(now) {
                Frame::At { offset, moving } => {
                    seen.push(offset);
                    if !moving {
                        return (seen, now - start);
                    }
                }
                Frame::Gone => return (seen, now - start),
            }
        }
        (seen, limit)
    }

    #[test]
    fn a_long_pull_or_a_flick_puts_the_sheet_away_and_a_nudge_does_not() {
        assert!(dismisses(200., 0., 600.));
        assert!(dismisses(20., 1200., 600.));
        assert!(!dismisses(60., 200., 600.));
        assert!(!dismisses(0., 2000., 600.));
        assert!(!dismisses(300., -800., 600.));
    }

    #[test]
    fn a_let_go_sheet_springs_home_without_passing_it() {
        let drag = sheet(600.);
        let start = Instant::now();
        drag.state.borrow_mut().release(120., 0., start);
        let (seen, took) = run(&drag, start, 120, Duration::from_secs(2));
        assert!(seen.iter().all(|offset| *offset >= 0.));
        assert!(seen.windows(2).all(|pair| pair[1] <= pair[0] + 0.01));
        assert_eq!(seen.last().copied(), Some(0.));
        assert!(took < Duration::from_millis(700), "took {took:?}");
    }

    #[test]
    fn a_flick_leaves_sooner_than_a_slow_let_go() {
        let start = Instant::now();
        let slow = sheet(600.);
        slow.state.borrow_mut().release(250., 0., start);
        let (_, slow_took) = run(&slow, start, 120, Duration::from_secs(2));
        let fast = sheet(600.);
        fast.state.borrow_mut().release(250., 4000., start);
        let (seen, fast_took) = run(&fast, start, 120, Duration::from_secs(2));
        assert!(seen.windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!(fast.frame(start + fast_took), Frame::Gone);
        assert!(fast_took < slow_took);
        assert!(slow_took < Duration::from_millis(500), "took {slow_took:?}");
    }

    #[test]
    fn a_sheet_opens_on_the_same_spring_and_can_be_sent_back_mid_way() {
        let drag = sheet(600.);
        let start = Instant::now();
        drag.open(600., start);
        let (seen, _) = run(&drag, start, 120, Duration::from_millis(100));
        let mid = seen.last().copied().unwrap_or_default();
        assert!(mid > 0. && mid < 600.);
        assert!(drag.dismiss(start + Duration::from_millis(100)));
        let (after, _) = run(
            &drag,
            start + Duration::from_millis(100),
            60,
            Duration::from_secs(2),
        );
        assert!(after.first().is_some_and(|first| (first - mid).abs() < 60.));
        assert_eq!(drag.frame(start + Duration::from_secs(3)), Frame::Gone);
    }

    #[test]
    fn with_motion_off_the_sheet_jumps_home_or_away() {
        let drag = sheet(600.);
        drag.set_pace(0.);
        let now = Instant::now();
        drag.open(600., now);
        assert_eq!(
            drag.frame(now),
            Frame::At {
                offset: 0.,
                moving: false
            }
        );
        assert!(!drag.dismiss(now));
        drag.state.borrow_mut().release(400., 0., now);
        assert_eq!(drag.frame(now), Frame::Gone);
    }

    #[test]
    fn a_leaving_sheet_is_gone_only_once_wholly_off_the_screen() {
        let drag = sheet(600.);
        drag.state.borrow_mut().measure(600., 300., 1000.);
        let start = Instant::now();
        drag.state.borrow_mut().release(250., 4000., start);
        let (seen, took) = run(&drag, start, 120, Duration::from_secs(2));
        assert!(seen.iter().any(|offset| *offset > 600.));
        assert!(seen.iter().all(|offset| *offset < 700.));
        assert_eq!(drag.frame(start + took), Frame::Gone);
    }

    #[test]
    fn draws_close_together_do_not_run_the_spring_twice() {
        let drag = sheet(600.);
        let start = Instant::now();
        drag.state.borrow_mut().release(200., 0., start);
        let first = drag.frame(start + Duration::from_millis(8));
        let again = drag.frame(start + Duration::from_millis(9));
        assert_eq!(first, again);
    }
}
