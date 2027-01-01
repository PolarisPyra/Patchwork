use std::fmt;
use std::rc::Rc;

use crate::context::Context;
use crate::element::ElementId;

/// What a handler listens for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    PointerDown,
    PointerUp,
    PointerMove,
    Activate,
    Key,
    Text,
    Focus,
    Blur,
    Scroll,
}

/// Something that happened to an element.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A pointer position in dp on Android.
    PointerDown {
        x: f32,
        y: f32,
    },
    /// A pointer position in dp on Android.
    PointerUp {
        x: f32,
        y: f32,
    },
    /// The first pointer's position in dp on Android, reported during movement.
    PointerMove {
        x: f32,
        y: f32,
    },
    Activate,
    Key {
        key: String,
        pressed: bool,
    },
    Text(String),
    Focus,
    Blur,
    Scroll {
        dx: f32,
        dy: f32,
    },
}

impl Event {
    #[must_use]
    pub fn kind(&self) -> EventKind {
        match self {
            Self::PointerDown { .. } => EventKind::PointerDown,
            Self::PointerUp { .. } => EventKind::PointerUp,
            Self::PointerMove { .. } => EventKind::PointerMove,
            Self::Activate => EventKind::Activate,
            Self::Key { .. } => EventKind::Key,
            Self::Text(_) => EventKind::Text,
            Self::Focus => EventKind::Focus,
            Self::Blur => EventKind::Blur,
            Self::Scroll { .. } => EventKind::Scroll,
        }
    }
}

/// Whether an event goes on up to the element's ancestors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Propagation {
    Continue,
    Stop,
}

type HandlerFn = dyn Fn(&Event, &mut Context) -> Propagation;

/// An event handler attached to an element.
#[derive(Clone)]
pub struct Handler(Rc<HandlerFn>);

impl Handler {
    pub fn new(handler: impl Fn(&Event, &mut Context) -> Propagation + 'static) -> Self {
        Self(Rc::new(handler))
    }

    pub fn call(&self, event: &Event, cx: &mut Context) -> Propagation {
        (self.0)(event, cx)
    }
}

impl fmt::Debug for Handler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Handler")
    }
}

/// How an event travelled: the elements whose handlers ran, innermost first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dispatch {
    pub handled_by: Vec<ElementId>,
    pub stopped: bool,
}

impl Dispatch {
    #[must_use]
    pub fn handled(&self) -> bool {
        !self.handled_by.is_empty()
    }
}
