use std::time::Duration;

use loom_core::Event;

use crate::TouchPhase;

/// What a pointer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Touch,
    Pen,
}

/// A pointer's step, the same whatever device it came from, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerEvent {
    pub id: u64,
    pub kind: PointerKind,
    pub phase: TouchPhase,
    pub x: f32,
    pub y: f32,
    pub time: Duration,
}

/// Which way a mouse button went, or none for a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    Down,
    Move,
    Up,
}

/// The mouse's pointer id, apart from any touch id.
pub const MOUSE_ID: u64 = u64::MAX;

impl PointerEvent {
    /// A touch reported in physical pixels at `scale` physical pixels to a logical one.
    #[must_use]
    pub fn from_touch(
        id: u64,
        phase: TouchPhase,
        (x, y): (f32, f32),
        scale: f32,
        time: Duration,
    ) -> Self {
        let scale = if scale > 0. { scale } else { 1. };
        Self {
            id,
            kind: PointerKind::Touch,
            phase,
            x: x / scale,
            y: y / scale,
            time,
        }
    }

    /// A mouse step, already in logical pixels.
    #[must_use]
    pub fn from_mouse(action: MouseAction, (x, y): (f32, f32), time: Duration) -> Self {
        Self {
            id: MOUSE_ID,
            kind: PointerKind::Mouse,
            phase: match action {
                MouseAction::Down => TouchPhase::Started,
                MouseAction::Move => TouchPhase::Moved,
                MouseAction::Up => TouchPhase::Ended,
            },
            x,
            y,
            time,
        }
    }

    /// The Loom event this step dispatches as, if any: a cancelled pointer dispatches nothing.
    #[must_use]
    pub fn to_event(&self) -> Option<Event> {
        let (x, y) = (self.x, self.y);
        match self.phase {
            TouchPhase::Started => Some(Event::PointerDown { x, y }),
            TouchPhase::Moved => Some(Event::PointerMove { x, y }),
            TouchPhase::Ended => Some(Event::PointerUp { x, y }),
            TouchPhase::Cancelled => None,
        }
    }
}
