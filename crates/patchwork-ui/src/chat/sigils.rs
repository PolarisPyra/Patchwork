//! The characters that open the composer's menus for files, skills, agents and commands.
//!
//! The user can type a different one for each, but what is sent
//! always uses the default, which is what the agents and the backend read. The changed ones are
//! kept in the app state under `sigils`.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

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

#[cfg(test)]
mod tests {
    use super::{SigilKind, chat_token, from_saved, referenced_chats};

    #[test]
    fn a_picked_chat_counts_while_its_name_is_written() {
        let picked = vec![
            ("# Fix login".to_string(), "a".to_string()),
            ("# Ship it".to_string(), "b".to_string()),
        ];
        assert_eq!(
            referenced_chats("continue the work in # Fix login, please", &picked),
            vec!["a".to_string()]
        );
        assert!(referenced_chats("continue in # Fix loginpage", &picked).is_empty());
        assert_eq!(
            referenced_chats("# Ship it", &picked),
            vec!["b".to_string()]
        );
    }

    #[test]
    fn the_word_at_the_end_opens_the_chats() {
        assert_eq!(chat_token("go on in #Fi", '#'), Some((9, "fi".to_string())));
        assert_eq!(chat_token("#", '#'), Some((0, String::new())));
        assert_eq!(chat_token("go on in # ", '#'), None);
        assert_eq!(chat_token("go on", '#'), None);
    }

    #[test]
    fn a_saved_sigil_keeps_its_place_when_a_new_kind_wants_it() {
        let sigils = from_saved(Some(r##"{"skills":"#","agents":"!"}"##));
        assert_eq!(sigils.of(SigilKind::Skills), '#');
        assert_eq!(sigils.of(SigilKind::Agents), '!');
        assert_eq!(sigils.of(SigilKind::Files), '@');
        assert_eq!(sigils.of(SigilKind::Chats), '%');
    }

    #[test]
    fn saved_sigils_that_clash_with_each_other_fall_back_to_the_defaults() {
        let sigils = from_saved(Some(r#"{"skills":"!","agents":"!"}"#));
        assert_eq!(sigils.of(SigilKind::Skills), '$');
        assert_eq!(sigils.of(SigilKind::Chats), '#');
    }
}
