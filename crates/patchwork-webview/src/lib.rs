//! Pages of a real browser, shown inside a Patchwork window.
//!
//! The page is drawn by the browser on the GPU and handed to the window system as it is, so it
//! moves at the display's own refresh rate and never passes through Patchwork's memory.
//!
//! On Linux a [`Display`] is a small private Wayland display that exactly one browser draws to.
//! Its frames go straight to a [`Pane`] inside Patchwork's window, on Wayland and on X11. It has
//! room for one window at a time and shows the one in front, so a page's pop-up takes the place of
//! the page until it closes.

// Rust guideline compliant 2026-10-09

pub use cursor_icon::CursorIcon as Cursor;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{Display, Pane, Target, connect};

#[cfg(any(target_os = "windows", target_os = "macos"))]
mod embedded;
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub use embedded::{Display, Listener, Page, Speaker, Target, connect};
#[cfg(target_os = "macos")]
pub use embedded::Edit;

#[cfg(target_os = "windows")]
mod pane;
#[cfg(target_os = "windows")]
pub use pane::Pane;

/// The room a page has: its size in logical pixels, and the device pixels to each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Width in logical pixels.
    pub width: u32,
    /// Height in logical pixels.
    pub height: u32,
    /// Device pixels to a logical one.
    pub scale: f64,
}

impl Default for View {
    /// The size of a page nobody is looking at.
    fn default() -> Self {
        Self {
            width: 1280,
            height: 800,
            scale: 1.,
        }
    }
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    /// The main button.
    Left,
    /// The wheel, pressed.
    Middle,
    /// The button that opens a menu.
    Right,
    /// Goes back a page.
    Back,
    /// Goes forward a page.
    Forward,
}

/// The keys held down while the mouse is used, which change what it does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each key is down or not")]
pub struct Modifiers {
    /// Control.
    pub control: bool,
    /// Shift.
    pub shift: bool,
    /// Alt, or Option.
    pub alt: bool,
    /// The Windows key, or Command.
    pub logo: bool,
}

/// Something the mouse did over a page. Places are logical pixels from the page's top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pointer {
    /// It moved.
    Move {
        /// From the left.
        x: f64,
        /// From the top.
        y: f64,
    },
    /// It left the page.
    Leave,
    /// A button went down where the pointer is.
    Press(Button),
    /// A button came up where the pointer is.
    Release(Button),
    /// The wheel or touchpad scrolled, in pixels to move the page's content by.
    Scroll {
        /// Rightward movement.
        x: f64,
        /// Downward movement.
        y: f64,
        /// Whether it came from a wheel that turns in steps.
        wheel: bool,
    },
}
