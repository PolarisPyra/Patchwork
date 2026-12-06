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
