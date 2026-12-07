pub(super) const CTRL: u8 = 1;
pub(super) const ALT: u8 = 2;
pub(super) const SHIFT: u8 = 4;
pub(super) const SUPER: u8 = 8;

pub(super) const MODIFIERS: [(u8, &str); 4] = [
    (CTRL, "control"),
    (SUPER, "platform"),
    (ALT, "alt"),
    (SHIFT, "shift"),
];

const KEYS: &[&str] = &[
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "q",
    "r",
    "s",
    "t",
    "u",
    "v",
    "w",
    "x",
    "y",
    "z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "`",
    "-",
    "=",
    "[",
    "]",
    "\\",
    ";",
    "'",
    ",",
    ".",
    "/",
    "space",
    "enter",
    "backspace",
    "tab",
    "escape",
    "capslock",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "pageup",
    "pagedown",
    "insert",
    "delete",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
    "printscreen",
    "scrolllock",
    "pause",
    "menu",
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub(super) struct Chord {
    pub(super) mods: u8,
    pub(super) key: Option<&'static str>,
}

fn unshifted(symbol: &str) -> Option<&'static str> {
    Some(match symbol {
        "~" => "`",
        "!" => "1",
        "@" => "2",
        "#" => "3",
        "$" => "4",
        "%" => "5",
        "^" => "6",
        "&" => "7",
        "*" => "8",
        "(" => "9",
        ")" => "0",
        "_" => "-",
        "+" | "plus" => "=",
        "{" => "[",
        "}" => "]",
        "|" => "\\",
        ":" => ";",
        "\"" => "'",
        "<" => ",",
        ">" => ".",
        "?" => "/",
        _ => return None,
    })
}

fn modifier(name: &str) -> Option<u8> {
    Some(match name {
        "mod" | "ctrl" | "control" | "ctl" => CTRL,
        "alt" | "option" | "opt" => ALT,
        "shift" => SHIFT,
        "super" | "cmd" | "command" | "win" | "windows" | "meta" | "platform" => SUPER,
        _ => return None,
    })
}

pub(super) fn cap_of(name: &str) -> Option<(&'static str, bool)> {
    let lower = name.to_lowercase();
    let name = match lower.as_str() {
        "esc" => "escape",
        "return" => "enter",
        "del" => "delete",
        "ins" => "insert",
        "pgup" | "page up" => "pageup",
        "pgdn" | "page down" => "pagedown",
        "spacebar" | " " => "space",
        "caps" | "caps lock" => "capslock",
        other => other,
    };
    if let Some(cap) = unshifted(name) {
        return Some((cap, true));
    }
    KEYS.iter().find(|k| **k == name).map(|k| (*k, false))
}

impl Chord {
    fn push_token(&mut self, token: &str, single_key: bool) -> bool {
        if let Some(bit) = modifier(&token.to_lowercase()) {
            self.mods |= bit;
            return true;
        }
        let Some((cap, shifted)) = cap_of(token) else {
            return false;
        };
        if single_key && self.key.is_some() {
            return false;
        }
        self.key = Some(cap);
        if shifted {
            self.mods |= SHIFT;
        }
        true
    }

    pub(super) fn from_stored(key: &str) -> Option<Self> {
        let mut chord = Self::default();
        for part in key.split('+') {
            if !chord.push_token(part, false) {
                return None;
            }
        }
        Some(chord)
    }

    pub(super) fn from_query(query: &str) -> Option<Self> {
        let words: Vec<&str> = query
            .split(|c: char| c == '+' || c.is_whitespace())
            .flat_map(|w| {
                if w.len() > 1 && w.contains('-') {
                    w.split('-').collect()
                } else {
                    vec![w]
                }
            })
            .filter(|w| !w.is_empty())
            .collect();
        let mut chord = Self::default();
        for word in &words {
            if !chord.push_token(word, true) {
                return None;
            }
        }
        let lone_letter = words.len() == 1 && words[0].chars().count() == 1;
        (!words.is_empty() && !lone_letter).then_some(chord)
    }

    pub(super) fn from_names(names: &[&str]) -> Vec<Self> {
        let mods = names
            .iter()
            .filter_map(|n| modifier(&n.to_lowercase()))
            .fold(0, |all, bit| all | bit);
        let keys: Vec<(&'static str, bool)> = names
            .iter()
            .filter(|n| modifier(&n.to_lowercase()).is_none())
            .filter_map(|n| cap_of(n))
            .collect();
        let one = |(cap, shifted): (&'static str, bool)| Self {
            mods: if shifted { mods | SHIFT } else { mods },
            key: Some(cap),
        };
        match keys.as_slice() {
            [] if mods != 0 => vec![Self { mods, key: None }],
            [] => Vec::new(),
            [key] => vec![one(*key)],
            many if mods == 0 => many.iter().copied().map(one).collect(),
            [.., last] => vec![one(*last)],
        }
    }

    pub(super) fn parts(self) -> Vec<String> {
        let mut parts: Vec<String> = MODIFIERS
            .into_iter()
            .filter(|(bit, _)| self.mods & bit != 0)
            .map(|(_, cap)| modifier_label(cap).to_owned())
            .collect();
        if let Some(key) = self.key {
            parts.push(key_label(key));
        }
        parts
    }
}

pub(super) fn modifier_label(cap: &str) -> &'static str {
    let mac = cfg!(target_os = "macos");
    match cap {
        "control" => "Ctrl",
        "alt" if mac => "Option",
        "alt" => "Alt",
        "shift" => "Shift",
        "platform" if mac => "Cmd",
        "platform" if cfg!(target_os = "windows") => "Win",
        "platform" => "Super",
        _ => "",
    }
}

pub(super) fn key_label(cap: &str) -> String {
    match cap {
        "escape" => "Esc".into(),
        "pageup" => "PgUp".into(),
        "pagedown" => "PgDn".into(),
        "capslock" => "Caps Lock".into(),
        "printscreen" => "PrtSc".into(),
        "scrolllock" => "ScrLk".into(),
        other => patchwork_ui::text::display_title(other),
    }
}
