use loom_core::Event;

/// A key, named the same on every platform.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Char(char),
    Other(String),
}

impl Key {
    /// Reads a key name as GPUI, the DOM, Android or `UIKit` spell it.
    #[must_use]
    pub fn normalize(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        let bare = lower
            .strip_prefix("keycode_")
            .or_else(|| lower.strip_prefix("uikeyinput"))
            .unwrap_or(&lower);
        match bare {
            "enter" | "return" | "\r" | "\n" => Self::Enter,
            "escape" | "esc" => Self::Escape,
            "tab" | "\t" => Self::Tab,
            "backspace" | "del" => Self::Backspace,
            "delete" | "forward_del" => Self::Delete,
            "space" | " " | "spacebar" => Self::Space,
            "up" | "arrowup" | "dpad_up" | "uparrow" => Self::Up,
            "down" | "arrowdown" | "dpad_down" | "downarrow" => Self::Down,
            "left" | "arrowleft" | "dpad_left" | "leftarrow" => Self::Left,
            "right" | "arrowright" | "dpad_right" | "rightarrow" => Self::Right,
            "home" | "move_home" => Self::Home,
            "end" | "move_end" => Self::End,
            "pageup" | "page_up" => Self::PageUp,
            "pagedown" | "page_down" => Self::PageDown,
            _ => {
                let mut chars = name.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Self::Char(c.to_ascii_lowercase()),
                    _ => Self::Other(lower),
                }
            }
        }
    }

    /// The name Loom events carry.
    #[must_use]
    pub fn name(&self) -> String {
        match self {
            Self::Char(c) => c.to_string(),
            Self::Other(name) => name.clone(),
            named => format!("{named:?}").to_ascii_lowercase(),
        }
    }
}

/// Held modifier keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each modifier key is held or not, independently"
)]
pub struct Modifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

impl Modifiers {
    /// Splits a chord like `ctrl-shift-a` into its modifiers and key.
    #[must_use]
    pub fn parse(chord: &str) -> (Self, Key) {
        let mut modifiers = Self::default();
        let parts: Vec<&str> = chord.split(['-', '+']).collect();
        let (key, held) = match parts.split_last() {
            Some((last, held)) if !last.is_empty() => (*last, held),
            _ => (
                "-",
                parts.get(..parts.len().saturating_sub(2)).unwrap_or(&[]),
            ),
        };
        for part in held {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => modifiers.control = true,
                "alt" | "option" | "opt" => modifiers.alt = true,
                "shift" => modifiers.shift = true,
                "cmd" | "command" | "meta" | "super" | "win" | "platform" => {
                    modifiers.platform = true;
                }
                _ => {}
            }
        }
        (modifiers, Key::normalize(key))
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }
}

/// A key going down or up, as a Loom event.
#[must_use]
pub fn key_event(name: &str, pressed: bool) -> Event {
    Event::Key {
        key: Key::normalize(name).name(),
        pressed,
    }
}

#[cfg(test)]
mod tests {
    use loom_core::Event;

    use super::{Key, Modifiers, key_event};

    #[test]
    fn platform_key_names_come_out_the_same() {
        assert_eq!(Key::normalize("Return"), Key::Enter);
        assert_eq!(Key::normalize("KEYCODE_DPAD_LEFT"), Key::Left);
        assert_eq!(Key::normalize("ArrowUp"), Key::Up);
        assert_eq!(Key::normalize("UIKeyInputEscape"), Key::Escape);
        assert_eq!(Key::normalize("A"), Key::Char('a'));
        assert_eq!(Key::normalize("F13"), Key::Other("f13".into()));
        assert_eq!(Key::PageDown.name(), "pagedown");
        assert_eq!(
            key_event("Esc", true),
            Event::Key {
                key: "escape".into(),
                pressed: true
            }
        );
    }

    #[test]
    fn chords_split_into_modifiers_and_a_key() {
        let (mods, key) = Modifiers::parse("ctrl-shift-a");
        assert!(mods.control && mods.shift && !mods.alt && !mods.platform);
        assert_eq!(key, Key::Char('a'));
        let (mods, key) = Modifiers::parse("cmd+-");
        assert!(mods.platform);
        assert_eq!(key, Key::Char('-'));
        let (mods, key) = Modifiers::parse("enter");
        assert!(mods.is_empty());
        assert_eq!(key, Key::Enter);
    }
}
