//! What a menu does with the arrow keys, how it names a key, and where it opens: no drawing.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use gpui::{Anchor, Bounds, Edges, Keystroke, Pixels, Point, point, px};

/// The way an arrow key moves a menu's highlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuStep {
    /// To the row above, or round to the last.
    Up,
    /// To the row below, or round to the first.
    Down,
}

/// The row a menu highlights after `step` from `current`, given which rows can be picked.
///
/// Rows that cannot be picked are skipped, and the highlight wraps at either end. Down from
/// nothing goes to the first row that can be picked; up from nothing goes to the last.
#[must_use]
pub fn step_menu(pickable: &[bool], current: Option<usize>, step: MenuStep) -> Option<usize> {
    let first = pickable.iter().position(|p| *p);
    let last = pickable.iter().rposition(|p| *p);
    match step {
        MenuStep::Up => {
            let from = current.unwrap_or(0);
            pickable[..from.min(pickable.len())]
                .iter()
                .rposition(|p| *p)
                .or(last)
        }
        MenuStep::Down => {
            let Some(from) = current else {
                return first;
            };
            pickable
                .iter()
                .enumerate()
                .skip(from + 1)
                .find_map(|(i, p)| p.then_some(i))
                .or(first)
        }
    }
}

/// How a menu row names the key that runs it: `Ctrl+Shift+K` off macOS, `⌃⇧K` on it.
#[must_use]
pub fn key_label(key: &Keystroke) -> String {
    #[cfg(target_os = "macos")]
    const SEPARATOR: &str = "";
    #[cfg(not(target_os = "macos"))]
    const SEPARATOR: &str = "+";

    let m = &key.modifiers;
    let mut parts: Vec<&str> = Vec::new();
    if m.function {
        parts.push(if cfg!(target_os = "macos") {
            "fn"
        } else {
            "Fn"
        });
    }
    // macOS orders them ⌃⌥⇧⌘; Windows and Linux Ctrl+Alt+Shift+Win.
    for (on, mac, other) in [
        (m.control, "⌃", "Ctrl"),
        (m.alt, "⌥", "Alt"),
        (m.shift, "⇧", "Shift"),
        (m.platform, "⌘", "Win"),
    ] {
        if on {
            parts.push(if cfg!(target_os = "macos") {
                mac
            } else {
                other
            });
        }
    }
    let name = key_name(key.key.as_str());
    parts.push(&name);
    parts.join(SEPARATOR)
}

/// The printed name of one key, such as `Esc` for `escape` or `K` for `k`.
fn key_name(key: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let named = match key {
        "ctrl" => Some(if mac { "⌃" } else { "Ctrl" }),
        "alt" => Some(if mac { "⌥" } else { "Alt" }),
        "shift" => Some(if mac { "⇧" } else { "Shift" }),
        "cmd" => Some(if mac { "⌘" } else { "Win" }),
        "space" if mac => Some("Space"),
        "backspace" => Some(if mac { "⌫" } else { "Backspace" }),
        "delete" => Some(if mac { "⌫" } else { "Delete" }),
        "escape" => Some(if mac { "⎋" } else { "Esc" }),
        "enter" => Some(if mac { "⏎" } else { "Enter" }),
        "pagedown" => Some("Page Down"),
        "pageup" => Some("Page Up"),
        "left" => Some(if mac { "←" } else { "Left" }),
        "right" => Some(if mac { "→" } else { "Right" }),
        "up" => Some(if mac { "↑" } else { "Up" }),
        "down" => Some(if mac { "↓" } else { "Down" }),
        _ => None,
    };
    if let Some(named) = named {
        return named.to_string();
    }
    if key.len() == 1 {
        return key.to_uppercase();
    }
    let mut chars = key.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The corner of a trigger a dropdown attaches to and the offset away from it.
///
/// Pairing this with GPUI's `anchored().attach(...)` lets a dropdown flip to the opposite side
/// of its trigger when it does not fit in the window instead of sliding back over the trigger.
#[must_use]
pub fn dropdown_attachment(anchor: Anchor, offset: Pixels) -> (Anchor, Point<Pixels>) {
    let zero = px(0.);
    match anchor {
        Anchor::TopLeft => (Anchor::BottomLeft, point(zero, offset)),
        Anchor::TopCenter => (Anchor::BottomCenter, point(zero, offset)),
        Anchor::TopRight => (Anchor::BottomRight, point(zero, offset)),
        Anchor::BottomLeft => (Anchor::TopLeft, point(zero, -offset)),
        Anchor::BottomCenter => (Anchor::TopCenter, point(zero, -offset)),
        Anchor::BottomRight => (Anchor::TopRight, point(zero, -offset)),
        Anchor::LeftCenter => (Anchor::RightCenter, point(offset, zero)),
        Anchor::RightCenter => (Anchor::LeftCenter, point(-offset, zero)),
    }
}

/// Where the corner `anchor` of a dropdown goes: against the edge of `trigger` across from that
/// corner, `offset` away from it.
///
/// A `TopLeft` menu hangs below the trigger's bottom-left corner; a `BottomRight` one stands
/// above its top-right corner.
#[must_use]
pub fn dropdown_origin(anchor: Anchor, trigger: Bounds<Pixels>, offset: Pixels) -> Point<Pixels> {
    let (corner, delta) = dropdown_attachment(anchor, offset);
    trigger.corner(corner) + delta
}

/// The box a submenu is attached to: its row, widened by `across` on each side and `up` above
/// and below, so the submenu's first row lines up with the row that opened it.
#[must_use]
pub fn submenu_target(row: Bounds<Pixels>, across: Pixels, up: Pixels) -> Bounds<Pixels> {
    row.extend(Edges {
        top: up,
        right: across,
        bottom: up,
        left: across,
    })
}

/// Whether a submenu at `bounds` opened to the left of its parent menu at `parent`, as it does
/// when there is no room on the right.
#[must_use]
pub fn opens_left(bounds: Bounds<Pixels>, parent: Bounds<Pixels>) -> bool {
    bounds.center().x < parent.center().x
}
