//! The window system Patchwork itself runs on, where a browser's frames end up.

// Rust guideline compliant 2026-10-09

use std::os::fd::BorrowedFd;
use std::time::Duration;

use raw_window_handle::RawWindowHandle;
use smithay::backend::allocator::Format;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::utils::{Logical, Rectangle};

use super::shm::Pixels;
use super::wayland::Wayland;
use super::x11::X11;

/// What the window system said about something it was given.
#[derive(Debug)]
pub(super) enum Event {
    /// It is time to draw what follows the commit with this tag.
    Frame(u32),
    /// The commit with this tag reached the screen.
    Shown {
        tag: u32,
        time: Duration,
        refresh: Option<Duration>,
        sequence: u64,
        flags: u32,
    },
    /// The commit with this tag never reached the screen.
    Skipped(u32),
    /// The image is no longer read.
    Released(u64),
    /// The image can be shown from now on.
    Imported(u64),
    /// The image cannot be shown.
    Refused(u64),
}

/// The GPU pictures the window system takes, and the GPU it takes them on.
#[derive(Debug, Clone, Default)]
pub(super) struct Formats {
    pub(super) device: u64,
    pub(super) formats: Vec<Format>,
}

/// The screen a page is made for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Screen {
    pub(super) width: i32,
    pub(super) height: i32,
    /// Frames in a thousand seconds.
    pub(super) refresh: i32,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            width: 1920,
            height: 1080,
            refresh: 60_000,
        }
    }
}

/// What a layer shows.
#[derive(Debug, Clone, Copy)]
pub(super) enum Content<'a> {
    /// A picture on the GPU, imported under this number.
    Image(u64),
    /// A picture in memory.
    Pixels(Pixels<'a>),
    /// Nothing at all.
    Empty,
    /// What it showed before; only the next frame is asked for.
    Same,
}

/// The connection to the window system.
#[derive(Debug)]
pub(super) enum Host {
    Wayland(Box<Wayland>),
    X11(Box<X11>),
}

impl Host {
    pub(super) fn formats(&self) -> &Formats {
        match self {
            Self::Wayland(host) => host.formats(),
            Self::X11(host) => host.formats(),
        }
    }

    pub(super) fn screen(&self) -> Screen {
        match self {
            Self::Wayland(host) => host.screen(),
            Self::X11(host) => host.screen(),
        }
    }

    /// Starts to import a picture; an event with its number tells how that went.
    pub(super) fn import(&mut self, image: u64, buffer: &Dmabuf) {
        match self {
            Self::Wayland(host) => host.import(image, buffer),
            Self::X11(host) => host.import(image, buffer),
        }
    }

    /// Lets go of an imported picture.
    pub(super) fn forget(&mut self, image: u64) {
        match self {
            Self::Wayland(host) => host.forget(image),
            Self::X11(host) => host.forget(image),
        }
    }

    /// Takes a surface of Patchwork's window to show pages on, or `None` for a foreign one.
    pub(super) fn adopt(&mut self, target: RawWindowHandle) -> Option<u64> {
        match self {
            Self::Wayland(host) => host.adopt(target),
            Self::X11(host) => host.adopt(target),
        }
    }

    /// Makes a layer above everything else on `root`.
    pub(super) fn stack(&mut self, root: u64) -> Option<u64> {
        match self {
            Self::Wayland(host) => host.stack(root),
            Self::X11(host) => host.stack(root),
        }
    }

    /// Moves a stacked layer, in logical pixels from its root's top left.
    pub(super) fn place(&mut self, layer: u64, at: Rectangle<i32, Logical>, scale: f64) {
        match self {
            Self::Wayland(host) => host.place(layer, at),
            Self::X11(host) => host.place(layer, at, scale),
        }
    }

    /// Shows `content`, and reports back under `tag`. Gives whether it could.
    pub(super) fn show(&mut self, layer: u64, content: Content<'_>, tag: u32) -> bool {
        match self {
            Self::Wayland(host) => host.show(layer, content, tag),
            Self::X11(host) => host.show(layer, content, tag),
        }
    }

    /// Removes a layer, or gives an adopted surface back.
    pub(super) fn remove(&mut self, layer: u64) {
        match self {
            Self::Wayland(host) => host.remove(layer),
            Self::X11(host) => host.remove(layer),
        }
    }

    /// Reads what already arrived and gives everything the window system said.
    pub(super) fn events(&mut self) -> Vec<Event> {
        match self {
            Self::Wayland(host) => host.events(),
            Self::X11(host) => host.events(),
        }
    }

    /// Sends what is queued, then runs `wait` with the connection's file, which gives whether
    /// there is something to read. Gives `false` once the connection is gone.
    pub(super) fn wait(&mut self, wait: impl FnOnce(Option<BorrowedFd<'_>>) -> bool) -> bool {
        match self {
            Self::Wayland(host) => host.wait(wait),
            Self::X11(host) => host.wait(wait),
        }
    }
}
