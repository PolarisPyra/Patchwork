//! The mouse and keys over a page shown on a surface of the window, on Linux and Windows.
//!
//! The window gets the mouse and keys over the page and passes them on to the browser.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::rc::Rc;

use futures::channel::mpsc::UnboundedSender;
use gpui::{
    Bounds, Context, CursorStyle, DevicePixels, DispatchEventResult, KeyDownEvent, MouseButton,
    NavigationDirection, Pixels, PlatformInput, ScrollDelta, Window, px,
};
use patchwork_services::core::agent_tools::live;
use patchwork_webview::{Button, Cursor, Display, Modifiers, Pointer};

use super::{BrowserPane, Heard};

/// Pixels a page scrolls for one line of a wheel: a wheel turns three lines a step, and a step
/// scrolls a page 120 pixels.
const LINE_PIXELS: f32 = 40.;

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
pub(super) fn device_bounds(page: Bounds<Pixels>, scale: f32) -> Bounds<DevicePixels> {
    #[expect(clippy::cast_possible_truncation, reason = "places inside a window")]
    let device = |at: Pixels| DevicePixels((f32::from(at) * scale).round() as i32);
    Bounds {
        origin: gpui::point(device(page.origin.x), device(page.origin.y)),
        size: gpui::size(device(page.size.width), device(page.size.height)),
    }
}

/// Passes what the mouse does over the page at `place` on to `display`.
pub(super) fn pass_on(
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
                // Anything but exact pixels is a wheel's notches: lines, or on Linux and macOS
                // the pages gpui-fast reports too, which `pixel_delta` turns into pixels.
                let wheel = !matches!(e.delta, ScrollDelta::Pixels(_));
                let moved = e.delta.pixel_delta(px(LINE_PIXELS));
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
pub(super) fn style_of(cursor: Option<Cursor>) -> CursorStyle {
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
