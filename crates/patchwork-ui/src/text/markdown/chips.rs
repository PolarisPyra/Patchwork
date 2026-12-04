//! The chips of a user message: `/goal` as the first word, `$skill`, `&agent`, `@path` and a
//! chat named with `#`.

// Rust guideline compliant 2026-10-09

use std::ops::Range;

use crate::text::links::CHAT_SCHEME;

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

/// A user message as Markdown that reads as it was typed: every mark is escaped, so nothing in it
/// is styled, and its lines stay as they were broken.
///
/// Its chips are drawn in the inline-code style and its web addresses as links. Each of `chats`,
/// a chat's `# Title` and its id when the chat is still kept, is a chip that opens the chat.
#[must_use]
pub fn plain_with_chips(source: &str, chats: &[(String, Option<String>)]) -> String {
    let mut out = String::with_capacity(source.len() + 64);
    let lines: Vec<&str> = source.split('\n').map(str::trim_end).collect();
    for (n, line) in lines.iter().enumerate() {
        let body = line.trim_start_matches([' ', '\t']);
        for c in line[..line.len() - body.len()].chars() {
            out.push_str(if c == '\t' {
                "&nbsp;&nbsp;&nbsp;&nbsp;"
            } else {
                "&nbsp;"
            });
        }
        push_line(body, n == 0, chats, &mut out);
        if let Some(next) = lines.get(n + 1) {
            if !body.is_empty() && !next.trim().is_empty() {
                out.push('\\');
            }
            out.push('\n');
        }
    }
    out
}

/// One line of a user message, escaped, with its chips, named chats and web addresses.
fn push_line(line: &str, first: bool, chats: &[(String, Option<String>)], out: &mut String) {
    let mut spans: Vec<(Range<usize>, Option<String>)> = Vec::new();
    for (name, id) in chats {
        if name.is_empty() || name.contains('`') {
            continue;
        }
        for (start, _) in line.match_indices(name.as_str()) {
            let end = start + name.len();
            let before = line[..start]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace);
            let after = line[end..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || ".,!?;:)".contains(c));
            if before && after && free(&spans, &(start..end)) {
                let id = id.as_deref().filter(|id| {
                    id.chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
                });
                spans.push((
                    start..end,
                    Some(id.map_or_else(String::new, |id| format!("{CHAT_SCHEME}{id}"))),
                ));
            }
        }
    }
    for (range, _) in chip_spans(line, first) {
        if free(&spans, &range) {
            spans.push((range, Some(String::new())));
        }
    }
    for word in words(line) {
        let text = line[word.clone()].trim_end_matches(['.', ',', '!', '?', ';', ':', ')']);
        let range = word.start..word.start + text.len();
        let web = ["https://", "http://"].iter().any(|s| text.starts_with(s));
        if web && !text.contains(['<', '>']) && free(&spans, &range) {
            spans.push((range, None));
        }
    }
    spans.sort_by_key(|(r, _)| r.start);
    let mut at = 0;
    for (range, link) in spans {
        escape(&line[at..range.start], out);
        let text = &line[range.clone()];
        match link {
            None => {
                out.push('<');
                out.push_str(text);
                out.push('>');
            }
            Some(url) if url.is_empty() => {
                out.push('`');
                out.push_str(text);
                out.push('`');
            }
            Some(url) => {
                out.push_str("[`");
                out.push_str(text);
                out.push_str("`](");
                out.push_str(&url);
                out.push(')');
            }
        }
        at = range.end;
    }
    escape(&line[at..], out);
}

/// Where each word of `line` is, between whitespace.
fn words(line: &str) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    for (i, c) in line
        .char_indices()
        .chain(std::iter::once((line.len(), ' ')))
    {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                words.push(s..i);
                start = None;
            }
            _ => {}
        }
    }
    words
}

/// Whether `range` overlaps none of `spans`.
fn free<T>(spans: &[(Range<usize>, T)], range: &Range<usize>) -> bool {
    spans
        .iter()
        .all(|(s, _)| s.end <= range.start || s.start >= range.end)
}

/// `text` with every ASCII mark escaped, so Markdown reads none of it.
fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        if c.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(c);
    }
}

/// The chips in one line of a user message, with the sigil that starts each.
///
/// `/goal` counts only as the first word of the message (`at_start`). A `$skill` starts with a
/// lowercase letter, an `&agent` with a letter, and an `@path` holds a `.` or `/`.
pub(crate) fn chip_spans(text: &str, at_start: bool) -> Vec<(Range<usize>, char)> {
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
    use super::{chip_spans, plain_with_chips, with_chips};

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
    fn a_message_reads_as_typed() {
        assert_eq!(
            plain_with_chips("# Title\n**bold** _x_\n\n- item", &[]),
            "\\# Title\\\n\\*\\*bold\\*\\* \\_x\\_\n\n\\- item"
        );
        assert_eq!(
            plain_with_chips("    indented", &[]),
            "&nbsp;&nbsp;&nbsp;&nbsp;indented"
        );
    }

    #[test]
    fn a_message_keeps_its_chips_and_links() {
        let chats = [
            ("# Greeting, no task".to_string(), Some("c-1".to_string())),
            ("# Gone".to_string(), None),
        ];

        assert_eq!(
            plain_with_chips(
                "/goal # Greeting, no task and # Gone, see https://a.io/x_y.",
                &chats
            ),
            "`/goal` [`# Greeting, no task`](patchwork-chat:c-1) and `# Gone`\\, see <https://a.io/x_y>\\."
        );
        assert_eq!(
            plain_with_chips("use $review on @src/a.rs x# Gone", &chats),
            "use `$review` on `@src/a.rs` x\\# Gone"
        );
    }

    #[test]
    fn chips_become_inline_code_outside_fences() {
        assert_eq!(
            with_chips("/goal fix @src/a.rs\n```\n$skip\n```\nthen $review"),
            "`/goal` fix `@src/a.rs`\n```\n$skip\n```\nthen `$review`"
        );
    }
}
