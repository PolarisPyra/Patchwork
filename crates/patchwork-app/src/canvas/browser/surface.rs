//! The page on a surface of its own in the window, on Linux and Windows.
//!
//! The browser draws on the surface and the window places it and passes the mouse on.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    App, Bounds, Context, CursorStyle, DevicePixels, DispatchEventResult, KeyDownEvent,
    MouseButton, NavigationDirection, Pixels, PlatformInput, ScrollDelta, Window,
    WindowCompositionSurface, px,
};
use patchwork_services::core::agent_tools::live;
use patchwork_webview::{Button, Cursor, Display, Modifiers, Pointer, Target};

use super::{BrowserPane, Heard};

/// Pixels a page scrolls for one line of a wheel: a wheel turns three lines a step, and a step
/// scrolls a page 120 pixels.
const LINE_PIXELS: f32 = 40.;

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
        #[cfg(target_os = "windows")]
        attached.set_compositor_recreated_callback({
            // The window's surfaces are new ones after the graphics card was reset.
            let (display, tell) = (display.clone(), tell.clone());
            Rc::new(move |handle| attach(&display, &*handle, &tell))
        })?;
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

    /// Has `window` show what the browser put on the surface since.
    ///
    /// The surface is the window's, and Windows shows nothing new on it until the window says
    /// so, which it does as it goes over its surfaces here.
    #[cfg(target_os = "windows")]
    #[expect(
        clippy::unused_self,
        reason = "other systems change what is shown here"
    )]
    pub(super) fn renew(&mut self, window: &Window, _: &mut App) -> anyhow::Result<()> {
        window.enable_window_composition().map(drop)
    }

    /// Lets the page paste what was copied elsewhere.
    #[cfg(target_os = "linux")]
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

impl BrowserPane {
    /// Gives the page the keys.
    pub(super) fn focus_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
    }

    pub(super) fn key_down(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let stroke = &e.keystroke;
        let modifiers = keys_held(stroke.modifiers);
        let shortcut = stroke.modifiers.secondary(cx) && !stroke.modifiers.alt;
        match stroke.key.as_str() {
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.send(live::Input::Text(text));
                }
            }
            "c" if shortcut => self.send(live::Input::Copy),
            key => {
                let typing = !(stroke.modifiers.control || stroke.modifiers.platform);
                let text = stroke
                    .key_char
                    .clone()
                    .filter(|_| typing)
                    .or_else(|| (key == "enter" && typing).then(|| "\r".to_string()))
                    .unwrap_or_default();
                self.send(live::Input::Key {
                    key: dom_key(key, &text),
                    text,
                    modifiers,
                });
            }
        }
        cx.stop_propagation();
    }
}

/// The device pixels `page` covers on a display of `scale`.
fn device_bounds(page: Bounds<Pixels>, scale: f32) -> Bounds<DevicePixels> {
    #[expect(clippy::cast_possible_truncation, reason = "places inside a window")]
    let device = |at: Pixels| DevicePixels((f32::from(at) * scale).round() as i32);
    Bounds {
        origin: gpui::point(device(page.origin.x), device(page.origin.y)),
        size: gpui::size(device(page.size.width), device(page.size.height)),
    }
}

/// Passes what the mouse does over the page at `place` on to `display`.
fn pass_on(
    display: Display,
    place: Rc<Cell<Bounds<Pixels>>>,
    over: Rc<Cell<bool>>,
    tell: UnboundedSender<Heard>,
) -> impl FnMut(&PlatformInput) -> DispatchEventResult + 'static {
    let mut holding = Modifiers::default();
    move |input| {
        let (at, modifiers) = match input {
            PlatformInput::MouseMove(e) => (e.position, e.modifiers),
            PlatformInput::MouseDown(e) => (e.position, e.modifiers),
            PlatformInput::MouseUp(e) => (e.position, e.modifiers),
            PlatformInput::Scroll(e) => (e.position, e.modifiers),
            PlatformInput::MouseExited(_) => {
                display.pointer(Pointer::Leave);
                if over.replace(false) {
                    let _ = tell.unbounded_send(Heard::Changed);
                }
                return DispatchEventResult::default();
            }
            _ => {
                return DispatchEventResult {
                    propagate: true,
                    default_prevented: false,
                };
            }
        };
        if !over.replace(true) {
            let _ = tell.unbounded_send(Heard::Changed);
        }
        let held = Modifiers {
            control: modifiers.control,
            shift: modifiers.shift,
            alt: modifiers.alt,
            logo: modifiers.platform,
        };
        if held != holding {
            holding = held;
            display.hold(held);
        }
        let at = at - place.get().origin;
        display.pointer(Pointer::Move {
            x: f64::from(f32::from(at.x)),
            y: f64::from(f32::from(at.y)),
        });
        match input {
            PlatformInput::MouseDown(e) => {
                let _ = tell.unbounded_send(Heard::Pressed);
                display.pointer(Pointer::Press(button(e.button)));
            }
            PlatformInput::MouseUp(e) => display.pointer(Pointer::Release(button(e.button))),
            PlatformInput::Scroll(e) => {
                let (moved, wheel) = match e.delta {
                    ScrollDelta::Pixels(moved) => (moved, false),
                    lines => (lines.pixel_delta(px(LINE_PIXELS)), true),
                };
                display.pointer(Pointer::Scroll {
                    x: f64::from(f32::from(moved.x)),
                    y: f64::from(f32::from(moved.y)),
                    wheel,
                });
            }
            _ => {}
        }
        DispatchEventResult::default()
    }
}

/// The page's name for mouse button `pressed`.
fn button(pressed: MouseButton) -> Button {
    match pressed {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
        MouseButton::Navigate(NavigationDirection::Back) => Button::Back,
        MouseButton::Navigate(NavigationDirection::Forward) => Button::Forward,
    }
}

/// The keys held with another key, as the page reads them.
fn keys_held(modifiers: gpui::Modifiers) -> live::Modifiers {
    live::Modifiers {
        alt: modifiers.alt,
        control: modifiers.control,
        meta: modifiers.platform,
        shift: modifiers.shift,
    }
}

/// How the pointer looks where the page wants `cursor`.
fn style_of(cursor: Option<Cursor>) -> CursorStyle {
    match cursor {
        Some(Cursor::Pointer) => CursorStyle::PointingHand,
        Some(Cursor::Text) => CursorStyle::IBeam,
        Some(Cursor::VerticalText) => CursorStyle::IBeamCursorForVerticalLayout,
        Some(Cursor::Crosshair | Cursor::Cell) => CursorStyle::Crosshair,
        Some(Cursor::Grab | Cursor::AllScroll | Cursor::Move) => CursorStyle::OpenHand,
        Some(Cursor::Grabbing) => CursorStyle::ClosedHand,
        Some(Cursor::NotAllowed | Cursor::NoDrop) => CursorStyle::OperationNotAllowed,
        Some(Cursor::ContextMenu) => CursorStyle::ContextualMenu,
        Some(Cursor::Copy) => CursorStyle::DragCopy,
        Some(Cursor::Alias) => CursorStyle::DragLink,
        Some(Cursor::ColResize) => CursorStyle::ResizeColumn,
        Some(Cursor::RowResize) => CursorStyle::ResizeRow,
        Some(Cursor::EResize) => CursorStyle::ResizeRight,
        Some(Cursor::WResize) => CursorStyle::ResizeLeft,
        Some(Cursor::NResize) => CursorStyle::ResizeUp,
        Some(Cursor::SResize) => CursorStyle::ResizeDown,
        Some(Cursor::EwResize) => CursorStyle::ResizeLeftRight,
        Some(Cursor::NsResize) => CursorStyle::ResizeUpDown,
        Some(Cursor::NwseResize | Cursor::NwResize | Cursor::SeResize) => {
            CursorStyle::ResizeUpLeftDownRight
        }
        Some(Cursor::NeswResize | Cursor::NeResize | Cursor::SwResize) => {
            CursorStyle::ResizeUpRightDownLeft
        }
        // The window cannot hide the pointer over one part of it, so a hidden one is an arrow.
        _ => CursorStyle::Arrow,
    }
}

/// The DOM name of the key gpui calls `key`, which types `text`.
fn dom_key(key: &str, text: &str) -> String {
    let named = match key {
        "enter" => "Enter",
        "tab" => "Tab",
        "escape" => "Escape",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "home" => "Home",
        "end" => "End",
        "space" => " ",
        _ if text.chars().count() == 1 => return text.to_string(),
        other => return other.to_string(),
    };
    named.to_string()
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, point, px, size};

    use super::{device_bounds, dom_key};

    #[test]
    fn surfaces_cover_device_pixels() {
        let page = Bounds {
            origin: point(px(4.), px(8.)),
            size: size(px(901.), px(609.)),
        };
        let placed = device_bounds(page, 2.);
        assert_eq!((placed.origin.x.0, placed.origin.y.0), (8, 16));
        assert_eq!((placed.size.width.0, placed.size.height.0), (1802, 1218));
    }

    #[test]
    fn gpui_keys_become_dom_keys() {
        assert_eq!(dom_key("enter", "\r"), "Enter");
        assert_eq!(dom_key("left", ""), "ArrowLeft");
        assert_eq!(dom_key("space", " "), " ");
        // A shifted letter is the character it types.
        assert_eq!(dom_key("a", "A"), "A");
        assert_eq!(dom_key("a", ""), "a");
    }
}
