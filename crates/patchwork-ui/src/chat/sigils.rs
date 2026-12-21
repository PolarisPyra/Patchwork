//! The characters that open the composer's menus for files, skills, agents and commands.
//!
//! The user can type a different one for each, but what is sent
//! always uses the default, which is what the agents and the backend read. The changed ones are
//! kept in the app state under `sigils`.

use std::collections::HashMap;
use std::ops::Range;

use gpui::Global;

const SPARE: [char; 8] = ['#', '!', '%', '^', '~', '+', '=', ';'];

/// The app state key the changed sigils are kept under.
pub const STATE_KEY: &str = "sigils";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SigilKind {
    Files,
    Skills,
    Agents,
    Commands,
    Chats,
}

/// Each kind, its key in the saved state, and what its menu does.
pub const SIGIL_KINDS: [(SigilKind, &str, &str); 5] = [
    (SigilKind::Files, "files", "Mention a file or folder"),
    (SigilKind::Skills, "skills", "Use a skill"),
    (SigilKind::Agents, "agents", "Summon an agent"),
    (SigilKind::Commands, "commands", "Run a command"),
    (SigilKind::Chats, "chats", "Bring in a chat"),
];

#[must_use]
pub fn default_sigil(kind: SigilKind) -> char {
    match kind {
        SigilKind::Files => '@',
        SigilKind::Skills => '$',
        SigilKind::Agents => '&',
        SigilKind::Commands => '/',
        SigilKind::Chats => '#',
    }
}

/// One symbol or punctuation mark: letters, digits and spaces are part of what is typed.
#[must_use]
pub fn is_sigil(c: char) -> bool {
    !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control()
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Sigils(HashMap<SigilKind, char>);

impl Global for Sigils {}

impl Default for Sigils {
    fn default() -> Self {
        Self(
            SIGIL_KINDS
                .iter()
                .map(|&(k, _, _)| (k, default_sigil(k)))
                .collect(),
        )
    }
}

impl Sigils {
    #[must_use]
    pub fn of(&self, kind: SigilKind) -> char {
        self.0
            .get(&kind)
            .copied()
            .unwrap_or_else(|| default_sigil(kind))
    }

    /// The kind `c` opens, if any.
    #[must_use]
    pub fn kind_of(&self, c: char) -> Option<SigilKind> {
        SIGIL_KINDS
            .iter()
            .map(|&(k, _, _)| k)
            .find(|&k| self.of(k) == c)
    }

    #[must_use]
    pub fn changed(&self) -> bool {
        *self != Self::default()
    }

    /// Why `c` cannot open `kind`'s menu, or `None` when it can.
    #[must_use]
    pub fn problem(&self, kind: SigilKind, c: char) -> Option<String> {
        if !is_sigil(c) {
            return Some("Use a single symbol, such as # or !".into());
        }
        SIGIL_KINDS
            .iter()
            .find(|&&(k, _, _)| k != kind && self.of(k) == c)
            .map(|(_, _, title)| format!("{c} already does: {title}"))
    }

    #[must_use]
    pub fn with(&self, kind: SigilKind, c: char) -> Self {
        let mut next = self.clone();
        next.0.insert(kind, c);
        next
    }

    /// `kind` back to its default; if another kind has taken that meanwhile, everything goes back.
    #[must_use]
    pub fn reset(&self, kind: SigilKind) -> Self {
        let next = self.with(kind, default_sigil(kind));
        if next.distinct() {
            next
        } else {
            Self::default()
        }
    }

    fn distinct(&self) -> bool {
        let mut chars: Vec<char> = SIGIL_KINDS.iter().map(|&(k, _, _)| self.of(k)).collect();
        chars.sort_unstable();
        chars.dedup();
        chars.len() == SIGIL_KINDS.len()
    }
}

/// The sigils kept as `saved`, the JSON under [`STATE_KEY`].
///
/// Two kinds sharing a character would be ambiguous, so a clash falls back to the defaults.
#[must_use]
pub fn from_saved(saved: Option<&str>) -> Sigils {
    let saved: HashMap<String, String> = saved
        .and_then(|json| serde_json::from_str(json).ok())
        .unwrap_or_default();
    let mut sigils = Sigils::default();
    let mut kept = Vec::new();
    for &(kind, key, _) in &SIGIL_KINDS {
        let mut chars = saved.get(key).map(|s| s.chars()).into_iter().flatten();
        if let (Some(c), None) = (chars.next(), chars.next())
            && is_sigil(c)
        {
            sigils.0.insert(kind, c);
            kept.push(kind);
        }
    }
    for &(kind, _, _) in &SIGIL_KINDS {
        let c = sigils.of(kind);
        let clash = SIGIL_KINDS
            .iter()
            .any(|&(k, _, _)| k != kind && sigils.of(k) == c);
        if clash
            && !kept.contains(&kind)
            && let Some(free) = SPARE
                .iter()
                .copied()
                .find(|&s| SIGIL_KINDS.iter().all(|&(k, _, _)| sigils.of(k) != s))
        {
            sigils.0.insert(kind, free);
        }
    }
    if sigils.distinct() {
        sigils
    } else {
        Sigils::default()
    }
}

/// The JSON kept under [`STATE_KEY`] for `sigils`: only the ones changed.
#[must_use]
pub fn to_saved(sigils: &Sigils) -> String {
    let changed: HashMap<&str, String> = SIGIL_KINDS
        .iter()
        .filter(|&&(k, _, _)| sigils.of(k) != default_sigil(k))
        .map(|&(k, key, _)| (key, sigils.of(k).to_string()))
        .collect();
    serde_json::to_string(&changed).unwrap_or_else(|_| "{}".into())
}

#[must_use]
pub fn referenced_chats(text: &str, picked: &[(String, String)]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for (name, id) in picked {
        let kept = text.match_indices(name.as_str()).any(|(at, _)| {
            text[at + name.len()..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || c.is_ascii_punctuation())
        });
        if kept && !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    ids
}

/// Where an edit of `old` into `new` put text in, as a range of `new`.
///
/// It is what lies between the text the two share at the start and at the end, so a paste, a
/// drop or a whole draft set at once is one range, and a typed character is one character.
#[must_use]
pub fn inserted(old: &str, new: &str) -> Range<usize> {
    let start: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let end: usize = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    start..new.len() - end
}

/// The chats written whole inside `within` of `text`, each as written and with its id.
///
/// `chats` gives each chat's id and title. A chat counts when `# Title` or `#Title` stands as
/// words of their own, all inside `within`, so a chat name pasted from elsewhere is taken in as
/// a picked one is, while typing a title out letter by letter is left to the menu. Longer titles
/// are matched first, so a title inside another is not taken for it.
#[must_use]
pub fn named_chats(
    text: &str,
    within: &Range<usize>,
    chats: &[(String, String)],
) -> Vec<(String, String)> {
    let mut chats: Vec<&(String, String)> = chats
        .iter()
        .filter(|(_, title)| !title.is_empty())
        .collect();
    chats.sort_by_key(|(_, title)| std::cmp::Reverse(title.len()));
    let mut taken: Vec<Range<usize>> = Vec::new();
    let mut found: Vec<(String, String)> = Vec::new();
    for (id, title) in chats {
        for name in [format!("# {title}"), format!("#{title}")] {
            for (start, _) in text.match_indices(name.as_str()) {
                let end = start + name.len();
                let whole = text[..start]
                    .chars()
                    .next_back()
                    .is_none_or(char::is_whitespace)
                    && text[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| c.is_whitespace() || ".,!?;:)".contains(c));
                let inside = within.start <= start && end <= within.end;
                let free = taken.iter().all(|t| t.end <= start || t.start >= end);
                if whole && inside && free {
                    taken.push(start..end);
                    if !found.iter().any(|(n, i)| *n == name && i == id) {
                        found.push((name.clone(), id.clone()));
                    }
                }
            }
        }
    }
    found
}

#[must_use]
pub fn chat_token(text: &str, sigil: char) -> Option<(usize, String)> {
    let start = text
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let word = text.get(start..)?;
    let query = word.strip_prefix(sigil)?;
    Some((start, query.to_lowercase()))
}
