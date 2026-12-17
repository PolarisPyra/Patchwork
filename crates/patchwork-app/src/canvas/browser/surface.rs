//! The page on a surface of its own in the window, on Linux.
//!
//! The browser draws on the surface and the window places it and passes the mouse on.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Bounds, CursorStyle, Pixels, Window, WindowCompositionSurface};
use patchwork_webview::{Display, Target};

use super::Heard;
use super::input::{device_bounds, pass_on, style_of};

/// The page on its surface in the window, which the browser lets go of when this is dropped.
pub(super) struct Shown {
    display: Display,
    /// Dropped after the browser let go of it.
    surface: WindowCompositionSurface,
    /// What the window's last frame holds, if the page was in it.
    drawn: Rc<RefCell<Weak<Drawn>>>,
    /// Where the page is in the window, for mapping the pointer onto it.
    place: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the pointer is over the page, which then says how it looks.
    over: Rc<Cell<bool>>,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.display.detach();
    }
}

impl Shown {
    /// Puts `display` on a new surface of `window`.
    pub(super) fn new(
        display: &Display,
        tell: &UnboundedSender<Heard>,
        window: &mut Window,
        _: &mut App,
    ) -> anyhow::Result<Self> {
        let (place, over) = (Rc::default(), Rc::default());
        let composition = window.enable_window_composition()?;
        let surface = composition.create_native_surface()?;
        composition.on_input(
            surface.id(),
            pass_on(
                display.clone(),
                Rc::clone(&place),
                Rc::clone(&over),
                tell.clone(),
            ),
        )?;
        let attached = surface.platform_surface()?;
        attach(display, &*attached.platform_handle()?, tell)?;
        Ok(Self {
            display: display.clone(),
            surface,
            drawn: Rc::default(),
            place,
            over,
        })
    }

    /// Takes the page off `window`.
    pub(super) fn remove(self, window: &Window) {
        let surface = self.surface.id();
        // The browser lets go of the surface before the window destroys it.
        drop(self);
        if let Err(error) = window
            .enable_window_composition()
            .and_then(|composition| composition.remove_surface(surface))
        {
            log::warn!("Could not remove the browser's surface: {error}");
        }
    }

    /// Lets the page paste what was copied elsewhere.
    pub(super) fn offer_copied(&self, cx: &App) {
        if let Some(text) = cx.read_from_clipboard().and_then(|copied| copied.text()) {
            self.display.offer(text);
        }
    }

    /// The page for the next frame of the window.
    pub(super) fn frame(&self) -> Frame {
        Frame {
            surface: self.surface.clone(),
            drawn: Rc::clone(&self.drawn),
            place: Rc::clone(&self.place),
            cursor: self.over.get().then(|| style_of(self.display.cursor())),
        }
    }
}

/// Shows `display` on the surface behind `handle`.
fn attach(
    display: &Display,
    handle: &dyn std::any::Any,
    tell: &UnboundedSender<Heard>,
) -> anyhow::Result<()> {
    let target = Target::new(handle)
        .ok_or_else(|| anyhow::anyhow!("the window's surface cannot show a page"))?;
    let tell = tell.clone();
    display.attach(target, move || {
        let _ = tell.unbounded_send(Heard::Changed);
    });
    Ok(())
}

/// The page in one frame of the window.
pub(super) struct Frame {
    surface: WindowCompositionSurface,
    drawn: Rc<RefCell<Weak<Drawn>>>,
    place: Rc<Cell<Bounds<Pixels>>>,
    /// How the pointer looks, when it is over the page.
    cursor: Option<CursorStyle>,
}

impl Frame {
    /// Puts the page at `page`.
    pub(super) fn place(self, page: Bounds<Pixels>, window: &mut Window, _: &mut App) -> Self {
        self.place.set(page);
        let bounds = device_bounds(page, window.scale_factor());
        if let Err(error) = self
            .surface
            .platform_surface()
            .and_then(|surface| surface.set_bounds(bounds))
        {
            log::warn!("Could not place the browser's surface: {error}");
        }
        window.with_global_id("browser-surface".into(), |id, window| {
            window.with_element_state(id, |_: Option<Rc<Drawn>>, _| {
                ((), Drawn::hold(&self.surface, &self.drawn))
            });
        });
        self
    }

    pub(super) fn paint(self, window: &mut Window, _: &mut App) {
        if let Some(cursor) = self.cursor {
            window.set_window_cursor_style(cursor);
        }
    }
}

/// Keeps the page on screen, for as long as a frame of the window holds it.
struct Drawn(WindowCompositionSurface);

impl Drawn {
    /// What a frame that draws the page holds on to.
    ///
    /// The window leaves a surface where it was put, so nothing else takes the page away when
    /// the chat, or the screen it is on, makes room for another.
    fn hold(surface: &WindowCompositionSurface, drawn: &RefCell<Weak<Self>>) -> Rc<Self> {
        if let Some(drawn) = drawn.borrow().upgrade() {
            return drawn;
        }
        let new = Rc::new(Self(surface.clone()));
        new.set(true);
        *drawn.borrow_mut() = Rc::downgrade(&new);
        new
    }

    fn set(&self, visible: bool) {
        if let Err(error) = self
            .0
            .platform_surface()
            .and_then(|surface| surface.set_visible(visible))
        {
            log::warn!("Could not show or hide the browser's surface: {error}");
        }
    }
}

impl Drop for Drawn {
    fn drop(&mut self) {
        self.set(false);
    }
}
