//! The page in a pane of its own in the window, on Windows and Linux.
//!
//! The browser draws into the pane, which the window places. The mouse over the page reaches the
//! window, which passes it on.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    App, Bounds, CursorStyle, DispatchEventResult, DispatchPhase, Hitbox, HitboxBehavior,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput,
    ScrollEvent, Window,
};
use patchwork_webview::{Display, Pane};

use super::Heard;
use super::input::{device_bounds, pass_on, style_of};

/// Passes the mouse over the page on to the browser.
type Input = Rc<RefCell<Box<dyn FnMut(&PlatformInput) -> DispatchEventResult>>>;

/// The page in its pane in the window, which the browser lets go of when this is dropped.
pub(super) struct Shown {
    display: Display,
    /// Dropped after the browser let go of it.
    pane: Rc<Pane>,
    /// What the window's last frame holds, if the page was in it.
    drawn: Rc<RefCell<Weak<Drawn>>>,
    /// Where the page is in the window, for mapping the pointer onto it.
    place: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the pointer is over the page, which then says how it looks.
    over: Rc<Cell<bool>>,
    input: Input,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.display.detach();
    }
}

impl Shown {
    /// Puts `display` in a new pane of `window`.
    pub(super) fn new(
        display: &Display,
        tell: &UnboundedSender<Heard>,
        window: &mut Window,
        _: &mut App,
    ) -> anyhow::Result<Self> {
        let (place, over) = (Rc::default(), Rc::default());
        let pane = Pane::new(window)?;
        let input: Input = Rc::new(RefCell::new(Box::new(pass_on(
            display.clone(),
            Rc::clone(&place),
            Rc::clone(&over),
            tell.clone(),
        ))));
        let tell = tell.clone();
        display.attach(pane.target()?, move || {
            let _ = tell.unbounded_send(Heard::Changed);
        });
        #[cfg(target_os = "windows")]
        pane.commit();
        Ok(Self {
            display: display.clone(),
            pane: Rc::new(pane),
            drawn: Rc::default(),
            place,
            over,
            input,
        })
    }

    /// Takes the page off the window.
    pub(super) fn remove(self, _: &Window) {
        drop(self);
    }

    /// Lets the page paste what was copied elsewhere.
    #[cfg(target_os = "linux")]
    pub(super) fn offer_copied(&self, cx: &App) {
        if let Some(text) = cx.read_from_clipboard().and_then(|copied| copied.text()) {
            self.display.offer(text);
        }
    }

    /// Puts what the browser changed in the pane on the screen.
    #[cfg(target_os = "windows")]
    #[expect(
        clippy::unnecessary_wraps,
        reason = "showing another page can fail on other systems"
    )]
    pub(super) fn renew(&mut self, _: &Window, _: &mut App) -> anyhow::Result<()> {
        self.pane.commit();
        Ok(())
    }

    /// The page for the next frame of the window.
    pub(super) fn frame(&self) -> Frame {
        Frame {
            pane: Rc::clone(&self.pane),
            drawn: Rc::clone(&self.drawn),
            place: Rc::clone(&self.place),
            over: Rc::clone(&self.over),
            input: Rc::clone(&self.input),
            cursor: self.over.get().then(|| style_of(self.display.cursor())),
            hitbox: None,
        }
    }
}

/// The page in one frame of the window.
pub(super) struct Frame {
    pane: Rc<Pane>,
    drawn: Rc<RefCell<Weak<Drawn>>>,
    place: Rc<Cell<Bounds<Pixels>>>,
    over: Rc<Cell<bool>>,
    input: Input,
    /// How the pointer looks, when it is over the page.
    cursor: Option<CursorStyle>,
    /// Where the page takes the mouse, once placed.
    hitbox: Option<Hitbox>,
}

impl Frame {
    /// Puts the page at `page`.
    pub(super) fn place(mut self, page: Bounds<Pixels>, window: &mut Window, _: &mut App) -> Self {
        self.place.set(page);
        let bounds = device_bounds(page, window.scale_factor());
        let (x, y) = (bounds.origin.x.0, bounds.origin.y.0);
        let (width, height) = (bounds.size.width.0, bounds.size.height.0);
        #[cfg(target_os = "windows")]
        self.pane.place(x, y, width, height);
        // A Wayland pane is placed in logical pixels, so it needs the display's scale.
        #[cfg(target_os = "linux")]
        self.pane.place(x, y, width, height, window.scale_factor());
        window.with_global_id("browser-pane".into(), |id, window| {
            window.with_element_state(id, |_: Option<Rc<Drawn>>, _| {
                ((), Drawn::hold(&self.pane, &self.drawn))
            });
        });
        self.hitbox = Some(window.insert_hitbox(page, HitboxBehavior::Normal));
        self
    }

    pub(super) fn paint(self, window: &mut Window, _: &mut App) {
        if let Some(cursor) = self.cursor {
            window.set_window_cursor_style(cursor);
        }
        let Some(hitbox) = self.hitbox else {
            return;
        };
        let pass = |input: &Input, event: PlatformInput| {
            (input.borrow_mut())(&event);
        };
        window.on_mouse_event({
            let (hitbox, input, over) = (hitbox.clone(), Rc::clone(&self.input), self.over);
            move |e: &MouseMoveEvent, phase, window, _| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if hitbox.is_hovered(window) {
                    pass(&input, PlatformInput::MouseMove(e.clone()));
                } else if over.get() {
                    pass(
                        &input,
                        PlatformInput::MouseExited(MouseExitEvent {
                            position: e.position,
                            pressed_button: e.pressed_button,
                            modifiers: e.modifiers,
                        }),
                    );
                }
            }
        });
        window.on_mouse_event({
            let (hitbox, input) = (hitbox.clone(), Rc::clone(&self.input));
            move |e: &MouseDownEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    pass(&input, PlatformInput::MouseDown(e.clone()));
                }
            }
        });
        window.on_mouse_event({
            let (hitbox, input) = (hitbox.clone(), Rc::clone(&self.input));
            move |e: &MouseUpEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    pass(&input, PlatformInput::MouseUp(e.clone()));
                }
            }
        });
        window.on_mouse_event({
            let input = Rc::clone(&self.input);
            move |e: &ScrollEvent, phase, window, _| {
                if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                    pass(&input, PlatformInput::Scroll(e.clone()));
                }
            }
        });
        window.on_mouse_event({
            let input = self.input;
            move |e: &MouseExitEvent, phase, _, _| {
                if phase == DispatchPhase::Bubble {
                    pass(&input, PlatformInput::MouseExited(e.clone()));
                }
            }
        });
    }
}

/// Keeps the page on screen, for as long as a frame of the window holds it.
struct Drawn(Rc<Pane>);

impl Drawn {
    /// What a frame that draws the page holds on to.
    ///
    /// The pane stays where it was put, so nothing else takes the page away when the chat, or
    /// the screen it is on, makes room for another.
    fn hold(pane: &Rc<Pane>, drawn: &RefCell<Weak<Self>>) -> Rc<Self> {
        if let Some(drawn) = drawn.borrow().upgrade() {
            return drawn;
        }
        let new = Rc::new(Self(Rc::clone(pane)));
        new.0.set_visible(true);
        *drawn.borrow_mut() = Rc::downgrade(&new);
        new
    }
}

impl Drop for Drawn {
    fn drop(&mut self) {
        self.0.set_visible(false);
    }
}
