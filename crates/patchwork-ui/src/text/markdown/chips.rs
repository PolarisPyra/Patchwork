//! The chips of a user message: `/goal` as a word of its own, `$skill`, `&agent`, `@path` and a
//! chat named with `#`.

use std::ops::Range;

/// The text with each chip wrapped in backticks, so the view draws it in the inline-code style.
///
/// Lines inside fenced code are left alone.
#[must_use]
pub fn with_chips(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + 16);
    let mut fenced = false;
    for line in source.split_inclusive('\n') {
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
        for (range, _) in chip_spans(line) {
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
/// Its chips are drawn in the inline-code style and its web addresses as links. Each of `named`,
/// such as a chat's `# Title` or a file's `@name`, is a chip that opens its link, if any.
#[must_use]
pub fn plain_with_chips(source: &str, named: &[(String, Option<String>)]) -> String {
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
        push_line(body, named, &mut out);
        if let Some(next) = lines.get(n + 1) {
            if !body.is_empty() && !next.trim().is_empty() {
                out.push('\\');
            }
            out.push('\n');
        }
    }
    out
}

/// Every whole-word occurrence of `name` in `line`, as byte ranges.
#[must_use]
pub fn word_spans(line: &str, name: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    for (start, _) in line.match_indices(name) {
        let end = start + name.len();
        let before = line[..start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        let after = line[end..]
            .chars()
            .next()
            .is_none_or(|c| c.is_whitespace() || ".,!?;:)".contains(c));
        if before && after {
            spans.push(start..end);
        }
    }
    spans
}

/// One line of a user message, escaped, with its chips, named chats and files, and web addresses.
fn push_line(line: &str, named: &[(String, Option<String>)], out: &mut String) {
    let mut spans: Vec<(Range<usize>, Option<String>)> = Vec::new();
    for (name, url) in named {
        if name.is_empty() || name.contains('`') {
            continue;
        }
        for range in word_spans(line, name) {
            if free(&spans, &range) {
                // A link with a space or bracket would end early in the Markdown.
                let url = url
                    .as_deref()
                    .filter(|u| !u.contains(|c: char| c.is_whitespace() || "()<>[]`".contains(c)));
                spans.push((range, Some(url.unwrap_or_default().to_owned())));
            }
        }
    }
    for (range, _) in chip_spans(line) {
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
/// `/goal` counts anywhere as a word of its own, since it moves to the front when sent. A
/// `$skill` starts with a
/// lowercase letter, an `&agent` with a letter, and an `@path` holds a `.` or `/`.
#[must_use]
pub fn chip_spans(text: &str) -> Vec<(Range<usize>, char)> {
    let mut spans = Vec::new();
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
                if &text[start..i] == "/goal" {
                    spans.push((start..i, '/'));
                    continue;
                }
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
