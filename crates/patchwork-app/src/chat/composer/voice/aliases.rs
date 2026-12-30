//! Opt-in local dictation alias rules applied to finalized voice transcripts.
//!
//! Aliases match case-insensitively on word boundaries in a single left-to-right pass so
//! replacements never recurse, project-scoped rules take priority over global rules, and longer
//! spoken phrases win over shorter prefixes.

use patchwork_client::local::core::settings::DictationAlias;

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

struct PreparedRule<'a> {
    /// Tokens of the spoken phrase, lowercased and split on whitespace runs.
    words: Vec<String>,
    written: &'a str,
    starts_word: bool,
    ends_word: bool,
    project_scoped: bool,
    char_len: usize,
    order: usize,
}

/// Applies active `aliases` (global plus `project_id`-scoped) to finalized voice transcript `raw`.
#[must_use]
pub(super) fn apply(raw: &str, aliases: &[DictationAlias], project_id: Option<&str>) -> String {
    if raw.is_empty() || aliases.is_empty() {
        return raw.to_owned();
    }

    let mut rules: Vec<PreparedRule<'_>> = aliases
        .iter()
        .enumerate()
        .filter_map(|(order, alias)| {
            let project_scoped = match alias.project_id.as_deref() {
                None => false,
                Some(rule_project) if project_id == Some(rule_project) => true,
                Some(_) => return None,
            };
            let spoken = alias.spoken.trim();
            let written = alias.written.trim();
            if spoken.is_empty() || written.is_empty() {
                return None;
            }
            let words: Vec<String> = spoken.split_whitespace().map(str::to_lowercase).collect();
            if words.is_empty() {
                return None;
            }
            let starts_word = spoken.chars().next().is_some_and(is_word_char);
            let ends_word = spoken.chars().last().is_some_and(is_word_char);
            Some(PreparedRule {
                words,
                written,
                starts_word,
                ends_word,
                project_scoped,
                char_len: spoken.chars().count(),
                order,
            })
        })
        .collect();

    if rules.is_empty() {
        return raw.to_owned();
    }

    // Project-scoped rules win over global rules; longer spoken phrases win over shorter ones.
    rules.sort_by(|a, b| {
        b.project_scoped
            .cmp(&a.project_scoped)
            .then_with(|| b.char_len.cmp(&a.char_len))
            .then_with(|| a.order.cmp(&b.order))
    });

    let mut out = String::with_capacity(raw.len());
    let mut pos = 0;
    let mut prev_char: Option<char> = None;

    while pos < raw.len() {
        if let Some((end, replacement)) = best_match(raw, pos, prev_char, &rules) {
            out.push_str(replacement);
            prev_char = raw[pos..end].chars().next_back();
            pos = end;
        } else {
            let ch = raw[pos..].chars().next().expect("pos < raw.len()");
            out.push(ch);
            prev_char = Some(ch);
            pos += ch.len_utf8();
        }
    }

    out
}

fn best_match<'a>(
    raw: &str,
    start: usize,
    prev_char: Option<char>,
    rules: &[PreparedRule<'a>],
) -> Option<(usize, &'a str)> {
    for rule in rules {
        if rule.starts_word && prev_char.is_some_and(is_word_char) {
            continue;
        }
        if let Some(end) = match_words(raw, start, &rule.words) {
            let next_char = raw[end..].chars().next();
            if rule.ends_word && next_char.is_some_and(is_word_char) {
                continue;
            }
            return Some((end, rule.written));
        }
    }
    None
}

/// Matches `words` starting at byte offset `start`, allowing any whitespace run between words,
/// comparing case-insensitively character-by-character.
fn match_words(raw: &str, start: usize, words: &[String]) -> Option<usize> {
    let mut pos = start;
    for (i, word) in words.iter().enumerate() {
        if i > 0 {
            let ws_start = pos;
            while let Some(ch) = raw[pos..].chars().next() {
                if ch.is_whitespace() {
                    pos += ch.len_utf8();
                } else {
                    break;
                }
            }
            if pos == ws_start {
                return None;
            }
        }
        pos = match_word_case_insensitive(raw, pos, word)?;
    }
    Some(pos)
}

fn match_word_case_insensitive(raw: &str, start: usize, lower_word: &str) -> Option<usize> {
    let mut pos = start;
    let mut expected = lower_word.chars();
    let mut next_expected = expected.next()?;
    while let Some(ch) = raw[pos..].chars().next() {
        let mut lowered = ch.to_lowercase();
        let first = lowered.next()?;
        if first != next_expected {
            return None;
        }
        for extra in lowered {
            if expected.next()? != extra {
                return None;
            }
        }
        pos += ch.len_utf8();
        match expected.next() {
            Some(c) => next_expected = c,
            None => return Some(pos),
        }
    }
    None
}
