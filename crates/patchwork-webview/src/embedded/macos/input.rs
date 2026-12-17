//! Keys, clicks and text for a page that come from its agent rather than from the person.

// Rust guideline compliant 2026-10-09

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSNotFound, NSPoint, NSProcessInfo, NSRange, NSString};
use objc2_web_kit::WKWebView;
use serde_json::Value;

/// The keys that have a name rather than a character: the name, the number the system knows the
/// key by (`kVK_Return` and its kin) and the character it stands for.
const NAMED: [(&str, u16, &str); 13] = [
    ("Enter", 36, "\r"),
    ("Tab", 48, "\t"),
    ("Escape", 53, "\u{1b}"),
    ("Backspace", 51, "\u{7f}"),
    ("Delete", 117, "\u{f728}"),
    ("ArrowUp", 126, "\u{f700}"),
    ("ArrowDown", 125, "\u{f701}"),
    ("ArrowLeft", 123, "\u{f702}"),
    ("ArrowRight", 124, "\u{f703}"),
    ("PageUp", 116, "\u{f72c}"),
    ("PageDown", 121, "\u{f72d}"),
    ("Home", 115, "\u{f729}"),
    ("End", 119, "\u{f72b}"),
];

/// The first of the characters that stand for keys which type nothing.
const FUNCTION_KEYS: char = '\u{f700}';

/// Something to do to a page as a person would, beyond using the mouse and typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Edit {
    /// Copies what is selected.
    Copy,
    /// Cuts what is selected.
    Cut,
    /// Pastes what was copied last.
    Paste,
    /// Selects everything.
    SelectAll,
    /// Takes back the last change.
    Undo,
    /// Does again what was taken back.
    Redo,
}

/// Does `edit` in `view`.
pub(super) fn edit(view: &WKWebView, edit: Edit) {
    let undo = view.undoManager();
    let action: Sel = match edit {
        Edit::Copy => sel!(copy:),
        Edit::Cut => sel!(cut:),
        Edit::Paste => sel!(paste:),
        Edit::SelectAll => sel!(selectAll:),
        Edit::Undo => {
            if let Some(undo) = undo.filter(|undo| undo.canUndo()) {
                undo.undo();
            }
            return;
        }
        Edit::Redo => {
            if let Some(undo) = undo.filter(|undo| undo.canRedo()) {
                undo.redo();
            }
            return;
        }
    };
    // SAFETY: these are actions, which take any sender or none.
    unsafe { view.tryToPerform_with(action, None) };
}

/// Types `text` where the cursor is.
pub(super) fn insert(view: &WKWebView, text: &str) {
    let text = NSString::from_str(text);
    let text: &AnyObject = &text;
    let nowhere = NSRange::new(NSNotFound as usize, 0);
    // SAFETY: a web view takes typed text this way, as every `NSTextInputClient` does, and the
    // range says to put it at the cursor.
    unsafe {
        let _: () = msg_send![view, insertText: text, replacementRange: nowhere];
    }
}

/// Presses or releases the key `params` tells of.
pub(super) fn key(view: &WKWebView, params: &Value) -> Result<(), String> {
    let name = params["key"].as_str().unwrap_or_default();
    let named = NAMED.iter().find(|(named, ..)| *named == name);
    let (code, typed) = named.map_or((0, name), |(_, code, typed)| (*code, *typed));
    if typed.chars().count() != 1 {
        return Err(format!("There is no key called {name}"));
    }
    let down = params["type"] != "keyUp";
    let flags = if typed.starts_with(|c| c >= FUNCTION_KEYS) {
        NSEventModifierFlags::Function
    } else {
        NSEventModifierFlags::empty()
    };
    let typed = NSString::from_str(typed);
    let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        if down { NSEventType::KeyDown } else { NSEventType::KeyUp },
        NSPoint::ZERO,
        flags,
        now(),
        window(view),
        None,
        &typed,
        &typed,
        false,
        code,
    )
    .ok_or("The key could not be made")?;
    if let Some(window) = view.window() {
        window.makeFirstResponder(Some(view));
    }
    if down {
        view.keyDown(&event);
    } else {
        view.keyUp(&event);
    }
    Ok(())
}

/// Does with the mouse what `params` tells.
pub(super) fn mouse(view: &WKWebView, params: &Value) -> Result<(), String> {
    let kind = params["type"].as_str().unwrap_or_default();
    let (event, pressure) = match kind {
        "mouseMoved" => (NSEventType::MouseMoved, 0.),
        "mousePressed" => (NSEventType::LeftMouseDown, 1.),
        "mouseReleased" => (NSEventType::LeftMouseUp, 0.),
        _ => return Err(format!("The mouse cannot do {kind}")),
    };
    if kind != "mouseMoved" && params["button"] != "left" {
        return Err("Only the left button can be pressed".into());
    }
    let place = |side: &str| params[side].as_f64().unwrap_or_default();
    // A web view counts from its top, as pages do.
    let at = view.convertPoint_toView(NSPoint::new(place("x"), place("y")), None);
    let clicks = params["clickCount"].as_i64().unwrap_or_default() as isize;
    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        event,
        at,
        NSEventModifierFlags::empty(),
        now(),
        window(view),
        None,
        0,
        clicks,
        pressure,
    )
    .ok_or("The click could not be made")?;
    match kind {
        "mouseMoved" => view.mouseMoved(&event),
        "mousePressed" => view.mouseDown(&event),
        _ => view.mouseUp(&event),
    }
    Ok(())
}

/// The time events are told in.
fn now() -> f64 {
    NSProcessInfo::processInfo().systemUptime()
}

/// The number of the window `view` is in.
fn window(view: &WKWebView) -> isize {
    view.window()
        .map_or(0, |window: Retained<_>| window.windowNumber())
}
