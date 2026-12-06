use std::time::Duration;

use loom_motion::drag::VelocityTracker;

use crate::TouchPhase;
use crate::pointer::PointerEvent;

/// How far a pointer moves before a press turns into a pan, where the platform gives no slop of
/// its own.
pub const TOUCH_SLOP: f32 = 8.;
/// How long a still press lasts before it counts as a long press.
pub const LONG_PRESS: Duration = Duration::from_millis(500);

/// What a pointer's steps add up to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    Tap {
        x: f32,
        y: f32,
    },
    LongPress {
        x: f32,
        y: f32,
    },
    PanStart {
        x: f32,
        y: f32,
    },
    /// The pointer stands `dx`, `dy` from where it went down.
    PanUpdate {
        dx: f32,
        dy: f32,
    },
    PanEnd {
        dx: f32,
        dy: f32,
        vx: f32,
        vy: f32,
    },
    Cancelled,
}

/// Which way a pan has to go to start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PanAxis {
    /// Any way, once the pointer is further than the slop from where it went down.
    #[default]
    Free,
    /// Sideways: further than the slop sideways, and further sideways than up or down.
    Horizontal,
    /// Up or down: further than the slop up or down, and further that way than sideways.
    Vertical,
}

impl PanAxis {
    /// Whether a pointer `dx`, `dy` from where it went down has started a pan.
    fn starts(self, dx: f32, dy: f32, slop: f32) -> bool {
        match self {
            Self::Free => dx.hypot(dy) > slop,
            Self::Horizontal => dx.abs() > slop && dx.abs() > dy.abs(),
            Self::Vertical => dy.abs() > slop && dy.abs() > dx.abs(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Idle,
    Pressed {
        id: u64,
        origin: (f32, f32),
        since: Duration,
    },
    Panning {
        id: u64,
        origin: (f32, f32),
    },
    /// A long press fired; the rest of the press is its own.
    Held {
        id: u64,
    },
}

/// Turns one pointer's steps into taps, long presses and pans. Other pointers are ignored while
/// one is down.
#[derive(Debug, Clone, PartialEq)]
///
/// A pan's release speed comes from a least-squares fit over the pointer's last 100 ms.
pub struct GestureRecognizer {
    state: State,
    slop: f32,
    long_press: Duration,
    axis: PanAxis,
    speed: (VelocityTracker, VelocityTracker),
}

impl Default for GestureRecognizer {
    fn default() -> Self {
        Self::with_thresholds(TOUCH_SLOP, LONG_PRESS)
    }
}

impl GestureRecognizer {
    #[must_use]
    pub fn with_thresholds(slop: f32, long_press: Duration) -> Self {
        Self {
            state: State::Idle,
            slop,
            long_press,
            axis: PanAxis::Free,
            speed: (VelocityTracker::default(), VelocityTracker::default()),
        }
    }

    /// The same recognizer, starting pans only along `axis`.
    #[must_use]
    pub fn with_axis(mut self, axis: PanAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Uses the platform's touch `slop`, in dp, from the next press on.
    pub fn set_slop(&mut self, slop: f32) {
        if slop.is_finite() && slop > 0. {
            self.slop = slop;
        }
    }

    /// Notes the pointer at `x`, `y` at `time` for its speed.
    fn track(&mut self, x: f32, y: f32, time: Duration) {
        self.speed.0.add(time, x);
        self.speed.1.add(time, y);
    }

    fn owns(&self, id: u64) -> bool {
        match self.state {
            State::Idle => true,
            State::Pressed { id: owner, .. }
            | State::Panning { id: owner, .. }
            | State::Held { id: owner } => owner == id,
        }
    }

    /// Feeds a pointer step, returning what it completes or begins.
    pub fn feed(&mut self, event: &PointerEvent) -> Vec<Gesture> {
        if !self.owns(event.id) {
            return Vec::new();
        }
        let mut out = Vec::new();
        if event.phase == TouchPhase::Moved || event.phase == TouchPhase::Ended {
            out.extend(self.tick(event.time));
        }
        let (x, y, time) = (event.x, event.y, event.time);
        if event.phase == TouchPhase::Started && self.state == State::Idle {
            self.speed.0.reset();
            self.speed.1.reset();
        }
        if event.phase != TouchPhase::Cancelled {
            self.track(x, y, time);
        }
        self.state = match (self.state, event.phase) {
            (State::Idle, TouchPhase::Started) => State::Pressed {
                id: event.id,
                origin: (x, y),
                since: time,
            },
            (State::Pressed { id, origin, since }, TouchPhase::Moved) => {
                if self.axis.starts(x - origin.0, y - origin.1, self.slop) {
                    out.push(Gesture::PanStart {
                        x: origin.0,
                        y: origin.1,
                    });
                    out.push(Gesture::PanUpdate {
                        dx: x - origin.0,
                        dy: y - origin.1,
                    });
                    State::Panning { id, origin }
                } else {
                    State::Pressed { id, origin, since }
                }
            }
            (State::Pressed { .. }, TouchPhase::Ended) => {
                out.push(Gesture::Tap { x, y });
                State::Idle
            }
            (State::Panning { id, origin }, TouchPhase::Moved) => {
                out.push(Gesture::PanUpdate {
                    dx: x - origin.0,
                    dy: y - origin.1,
                });
                State::Panning { id, origin }
            }
            (State::Panning { origin, .. }, TouchPhase::Ended) => {
                out.push(Gesture::PanEnd {
                    dx: x - origin.0,
                    dy: y - origin.1,
                    vx: self.speed.0.velocity_at(time),
                    vy: self.speed.1.velocity_at(time),
                });
                State::Idle
            }
            (State::Pressed { .. } | State::Panning { .. }, TouchPhase::Cancelled) => {
                out.push(Gesture::Cancelled);
                State::Idle
            }
            (State::Held { .. }, TouchPhase::Ended | TouchPhase::Cancelled) => State::Idle,
            (state, _) => state,
        };
        out
    }

    /// Lets time pass with no pointer step, firing a long press once a press has held still
    /// long enough.
    pub fn tick(&mut self, now: Duration) -> Option<Gesture> {
        let State::Pressed { id, origin, since } = self.state else {
            return None;
        };
        if now.saturating_sub(since) < self.long_press {
            return None;
        }
        self.state = State::Held { id };
        Some(Gesture::LongPress {
            x: origin.0,
            y: origin.1,
        })
    }

    #[must_use]
    pub fn is_tracking(&self) -> bool {
        self.state != State::Idle
    }
}
