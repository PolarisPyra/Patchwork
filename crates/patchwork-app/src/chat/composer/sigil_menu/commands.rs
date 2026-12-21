//! What the menu can list: the slash commands, the files and skills of a project, and how well each matches what is typed.

use indexmap::IndexSet;
use std::ops::Range;
use patchwork_domain::provider::{AgentKind, ProviderSlashCommand};
use patchwork_ui::chat::{sigils::SigilKind, sigils::Sigils, sigils::default_sigil};

/// Most files the menu offers at once.
pub(super) const FILE_LIMIT: usize = 8;

/// When a command runs: as soon as it is picked, when the message is sent, or by the agent.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Runs {
    Pick,
    Send,
    Agent,
}

/// `SLASH_COMMANDS`: the commands Patchwork offers for every agent.
pub(super) const SLASH_COMMANDS: [(&str, &str, Runs); 7] = [
    (
        "/model",
        "Switch the response model for this chat",
        Runs::Pick,
    ),
    (
        "/goal",
        "Keep working until a condition is met",
        Runs::Agent,
    ),
    ("/access", "Choose permissions for this chat", Runs::Pick),
    ("/role", "Choose a custom agent role", Runs::Pick),
    ("/new", "Start a fresh chat in this project", Runs::Send),
    (
        "/clear",
        "Delete this chat's messages and start the agent fresh",
        Runs::Send,
    ),
    (
        "/compact",
        "Summarise the conversation to free context",
        Runs::Send,
    ),
];

/// When one of Patchwork's own commands runs, or `None` for any other name.
pub(super) fn runs_of(name: &str) -> Option<Runs> {
    SLASH_COMMANDS
        .iter()
        .find(|&&(n, _, _)| n == name)
        .map(|&(_, _, runs)| runs)
}

/// The command Patchwork runs itself when `text` is the whole message, if it is one.
#[must_use]
pub fn local_command(text: &str) -> Option<&'static str> {
    SLASH_COMMANDS
        .iter()
        .find(|&&(name, _, runs)| runs != Runs::Agent && name == text)
        .map(|&(name, _, _)| name)
}

/// Whether `name`, typed later in a draft, goes to the front of the message when it is sent.
///
/// A command that runs on pick has already run, and `/new` and `/clear` only run as the whole
/// message. Every other command, the agent's own included, is read only at the start.
fn moves_to_front(name: &str) -> bool {
    match runs_of(name) {
        Some(Runs::Agent) | None => true,
        Some(Runs::Send) => name == "/compact",
        Some(Runs::Pick) => false,
    }
}

/// `text` with the first command typed later in it moved to the front, so it runs as if typed
/// first: `fix the tests /goal` is sent as `/goal fix the tests`.
///
/// Only a whole word naming one of Patchwork's commands or one of `provider`'s counts, outside
/// fenced code. `None` when `text` already starts with `/` or names no command.
#[must_use]
pub fn command_first(text: &str, provider: &[ProviderSlashCommand]) -> Option<String> {
    if text.trim_start().starts_with('/') {
        return None;
    }
    let known = |word: &str| {
        let ours = SLASH_COMMANDS.iter().any(|&(name, _, _)| name == word);
        let theirs = provider.iter().any(|c| {
            let name = c.name.strip_prefix('/').unwrap_or(&c.name);
            !name.starts_with("claude:") && word.get(1..) == Some(name)
        });
        (ours || theirs) && moves_to_front(word)
    };
    let mut fenced = false;
    let mut line_start = 0;
    let found = text.split_inclusive('\n').find_map(|line| {
        let at = line_start;
        line_start += line.len();
        let lead = line.trim_start();
        if lead.starts_with("```") || lead.starts_with("~~~") {
            fenced = !fenced;
            return None;
        }
        if fenced {
            return None;
        }
        let mut start = None;
        line.char_indices()
            .chain(std::iter::once((line.len(), ' ')))
            .find_map(|(i, c)| match (c.is_whitespace(), start) {
                (false, None) => {
                    start = Some(i);
                    None
                }
                (true, Some(s)) => {
                    start = None;
                    let word = &line[s..i];
                    (word.starts_with('/') && known(word)).then(|| at + s..at + i)
                }
                _ => None,
            })
    })?;
    let name = &text[found.clone()];
    // One space beside the command goes with it, so the words around it keep a single gap.
    let (before, after) = (&text[..found.start], &text[found.end..]);
    let rest = if let Some(before) = before.strip_suffix(' ') {
        format!("{before}{after}")
    } else {
        format!("{before}{}", after.strip_prefix(' ').unwrap_or(after))
    };
    let rest = rest.trim();
    Some(if rest.is_empty() {
        name.to_owned()
    } else {
        format!("{name} {rest}")
    })
}

/// How well a command name matches the typed query (without the sigil): lower is better, and
/// `None` drops the command. Prefixes rank above matches that start a word, which rank above any
/// match.
pub(super) fn command_score(name: &str, query: &str) -> Option<u8> {
    let bare = name.get(1..).unwrap_or_default();
    if bare == query {
        Some(0)
    } else if bare.starts_with(query) {
        Some(2)
    } else if bare
        .match_indices(query)
        .any(|(i, _)| i > 0 && bare[..i].ends_with(['-', '_', '/']))
    {
        Some(4)
    } else {
        bare.contains(query).then_some(6)
    }
}

/// The "@word", "$word", "&word" or "/word" the caret is at the end of, at the start of a line
/// or after a space.
#[derive(Clone)]
pub(super) struct Token {
    pub(super) kind: SigilKind,
    /// What was typed, with the default sigil in place of the user's.
    pub(super) text: String,
    pub(super) range: Range<usize>,
    /// The token is the whole draft, so a pick replaces the draft and can run a local command.
    pub(super) whole: bool,
}

impl Token {
    pub(super) fn query(&self) -> String {
        self.text[1..].to_lowercase()
    }
}

pub(super) fn token(content: &str, caret: usize, sigils: &Sigils) -> Option<Token> {
    let before = content.get(..caret)?;
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8());
    let raw = &before[start..];
    let first = raw.chars().next()?;
    let kind = sigils.kind_of(first)?;
    Some(Token {
        kind,
        text: format!("{}{}", default_sigil(kind), &raw[first.len_utf8()..]),
        range: start..caret,
        whole: content == raw,
    })
}

/// One entry: a path, or a command, skill or agent with the default sigil.
#[derive(PartialEq, Eq)]
pub(super) struct Item {
    pub(super) name: String,
    pub(super) description: String,
}

pub(super) struct Candidate {
    name: String,
    folded: String,
    depth: usize,
}

pub(super) fn index_files(files: Vec<String>) -> Vec<Candidate> {
    let mut paths = IndexSet::new();
    for file in &files {
        for (i, _) in file.match_indices('/') {
            let folder = &file[..=i];
            if !paths.contains(folder) {
                paths.insert(folder.to_owned());
            }
        }
    }
    paths.extend(files);
    let mut candidates: Vec<_> = paths
        .into_iter()
        .map(|name| Candidate {
            folded: name.to_lowercase(),
            depth: name.trim_end_matches('/').split('/').count(),
            name,
        })
        .collect();
    candidates.sort_by_key(|path| path.depth);
    candidates
}

pub(super) fn file_items(files: &[Candidate], query: &str) -> Vec<Item> {
    let prefix = files.iter().filter(|path| path.folded.starts_with(query));
    let basename_matches = |path: &Candidate| {
        path.folded
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .is_some_and(|name| name.starts_with(query))
    };
    let basename = files
        .iter()
        .filter(|path| !path.folded.starts_with(query) && basename_matches(path));
    let other = files.iter().filter(|path| {
        !path.folded.starts_with(query) && path.folded.contains(query) && !basename_matches(path)
    });
    prefix
        .chain(basename)
        .chain(other)
        .take(FILE_LIMIT)
        .map(|path| Item {
            name: path.name.clone(),
            description: String::new(),
        })
        .collect()
}

/// Patchwork's commands, then the agent's own, leaving out the ones Patchwork has and Claude's
/// copies of Patchwork's skills, which are under "$".
pub(super) fn commands(agent: AgentKind, provider: &[ProviderSlashCommand]) -> Vec<Item> {
    let builtin: Vec<&str> = SLASH_COMMANDS
        .iter()
        .map(|(name, _, _)| &name[1..])
        .collect();
    let fallback = if agent == AgentKind::OpenCode {
        "OpenCode command"
    } else {
        "Claude Code command"
    };
    SLASH_COMMANDS
        .iter()
        .map(|&(name, description, _)| Item {
            name: name.into(),
            description: (name == "/goal")
                .then(|| patchwork_domain::goal::goal_unavailable(agent))
                .flatten()
                .unwrap_or(description)
                .into(),
        })
        .chain(provider.iter().filter_map(|c| {
            let name = c.name.strip_prefix('/').unwrap_or(&c.name);
            (!builtin.contains(&name) && !name.starts_with("claude:")).then(|| Item {
                name: format!("/{name}"),
                description: c.description.clone().unwrap_or_else(|| fallback.into()),
            })
        }))
        .collect()
}

/// The entries whose names match `query`, best first.
pub(super) fn scored(items: Vec<Item>, query: &str) -> Vec<Item> {
    let mut scored: Vec<(u8, Item)> = items
        .into_iter()
        .filter_map(|item| {
            let score = command_score(&item.name.to_lowercase(), query).or_else(|| {
                (query.len() >= 3 && item.description.to_lowercase().contains(query)).then_some(8)
            })?;
            Some((score, item))
        })
        .collect();
    scored.sort_by_key(|(score, _)| *score);
    scored.into_iter().map(|(_, item)| item).collect()
}
