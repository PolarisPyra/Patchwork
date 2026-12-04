//! The chips of a user message: `/goal` as the first word, `$skill`, `&agent` and `@path`.

// Rust guideline compliant 2026-10-09

use std::ops::Range;

/// The text with each chip wrapped in backticks, so the view draws it in the inline-code style.
///
/// Lines inside fenced code are left alone, and only the first line can start with `/goal`.
#[must_use]
pub fn with_chips(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + 16);
    let mut fenced = false;
    for (n, line) in source.split_inclusive('\n').enumerate() {
        let lead = line.trim_start();
        if lead.starts_with("```") || lead.starts_with("~~~") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        if fenced {
            out.push_str(line);
            continue;
        }
        let mut at = 0;
        for (range, _) in chip_spans(line, n == 0) {
            out.push_str(&line[at..range.start]);
            out.push('`');
            out.push_str(&line[range.clone()]);
            out.push('`');
            at = range.end;
        }
        out.push_str(&line[at..]);
    }
    out
}

/// The chips in one line of a user message, with the sigil that starts each.
///
/// `/goal` counts only as the first word of the message (`at_start`). A `$skill` starts with a
/// lowercase letter, an `&agent` with a letter, and an `@path` holds a `.` or `/`.
pub(super) fn chip_spans(text: &str, at_start: bool) -> Vec<(Range<usize>, char)> {
    let mut spans = Vec::new();
    let lead = text.len() - text.trim_start().len();
    if at_start && text[lead..].starts_with("/goal") {
        let end = lead + "/goal".len();
        if text[end..].chars().next().is_none_or(char::is_whitespace) {
            spans.push((lead..end, '/'));
        }
    }
    let mut word_start = None;
    for (i, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (c.is_whitespace(), word_start) {
            (false, None) => word_start = Some(i),
            (true, Some(start)) => {
                word_start = None;
                let word = text[start..i].trim_end_matches(['.', ',', '!', '?', ';', ':', ')']);
                let Some(sigil) = word.chars().next().filter(|s| "$&@".contains(*s)) else {
                    continue;
                };
                let body = &word[1..];
                let valid = match sigil {
                    '$' => body.starts_with(|c: char| c.is_ascii_lowercase()),
                    '&' => body.starts_with(|c: char| c.is_ascii_alphabetic()),
                    _ => body.contains(['.', '/']),
                };
                let body_ok = body
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_:./~".contains(c));
                if valid && body_ok && spans.iter().all(|(r, _)| r.end <= start) {
                    spans.push((start..start + word.len(), sigil));
                }
            }
            _ => {}
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::{chip_spans, with_chips};

    fn chips(text: &str, at_start: bool) -> Vec<(&str, char)> {
        chip_spans(text, at_start)
            .into_iter()
            .map(|(r, sigil)| (&text[r], sigil))
            .collect()
    }

    #[test]
    fn sigils_mark_skills_agents_and_files() {
        assert_eq!(
            chips("use $review with &Explore on @src/main.rs.", false),
            [("$review", '$'), ("&Explore", '&'), ("@src/main.rs", '@')]
        );
    }

    #[test]
    fn goal_is_a_chip_only_at_the_start() {
        assert_eq!(chips("  /goal ship it", true), [("/goal", '/')]);
        assert!(chips("/goal ship it", false).is_empty());
        assert!(chips("/goals", true).is_empty());
    }

    #[test]
    fn prices_and_bare_names_are_not_chips() {
        assert!(chips("costs $5 for @someone and &", false).is_empty());
    }

    #[test]
    fn chips_become_inline_code_outside_fences() {
        assert_eq!(
            with_chips("/goal fix @src/a.rs\n```\n$skip\n```\nthen $review"),
            "`/goal` fix `@src/a.rs`\n```\n$skip\n```\nthen `$review`"
        );
    }
}
