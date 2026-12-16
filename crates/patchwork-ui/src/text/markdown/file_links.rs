//! The open icon after a reply's prose link to a file, which opens in the file panel.
//!
//! The kit draws a custom inline element as one box that cannot wrap, so the link stays the
//! kit's own wrapping link and only the icon is custom: [`marked`] writes a marker, an inline
//! code span starting with [`MARK`], right after each such link, and the view draws the marker
//! as the icon.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;

use crate::text::links::file_link;

/// The first character of the inline code that stands for a file link's icon. It is in Unicode's
/// private use area, so no reply writes it.
pub(super) const MARK: char = '\u{F8FF}';

/// `source` with a marker after each prose link to a file, or itself when it has none.
///
/// A link whose text is code, an image, and anything inside code are left alone.
#[must_use]
pub(super) fn marked(source: &str) -> Cow<'_, str> {
    if !source.contains("](") {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len() + 64);
    let mut fence: Option<&str> = None;
    for line in source.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if let Some(open) = ["```", "~~~"].into_iter().find(|f| trimmed.starts_with(f)) {
            fence = Some(open);
            out.push_str(line);
            continue;
        }
        mark_line(line, &mut out);
    }
    if out.len() == source.len() {
        Cow::Borrowed(source)
    } else {
        Cow::Owned(out)
    }
}

/// Copies `line` into `out`, with a marker after each prose link to a file.
fn mark_line(line: &str, out: &mut String) {
    let bytes = line.as_bytes();
    let (mut i, mut copied) = (0, 0);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'`' => i = past_code_span(bytes, i),
            b'[' if i == 0 || bytes[i - 1] != b'!' => {
                let Some((close, end)) = link_at(bytes, i) else {
                    i += 1;
                    continue;
                };
                let text = &line[i + 1..close];
                let target = line[close + 2..end].split_whitespace().next().unwrap_or("");
                let url = target.trim_start_matches('<').trim_end_matches('>');
                let prose = !text.trim().is_empty() && !text.trim_start().starts_with('`');
                if prose && !url.contains('`') && file_link(url).is_some() {
                    out.push_str(&line[copied..=end]);
                    out.push('`');
                    out.push(MARK);
                    out.push_str(url);
                    out.push('`');
                    copied = end + 1;
                }
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    out.push_str(&line[copied..]);
}

/// Where the code span opening at `start` ends, or just past its backticks when it never closes.
fn past_code_span(bytes: &[u8], start: usize) -> usize {
    let run = bytes[start..].iter().take_while(|b| **b == b'`').count();
    let mut i = start + run;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let close = bytes[i..].iter().take_while(|b| **b == b'`').count();
            if close == run {
                return i + close;
            }
            i += close;
        } else {
            i += 1;
        }
    }
    start + run
}

/// For a link opening at `start`, the index of its `]` and of the `)` that ends it.
fn link_at(bytes: &[u8], start: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut i = start;
    let close = loop {
        match bytes.get(i)? {
            b'\\' => i += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break i;
                }
            }
            _ => {}
        }
        i += 1;
    };
    if bytes.get(close + 1) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    let mut i = close + 1;
    loop {
        match bytes.get(i)? {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((close, i));
                }
            }
            _ => {}
        }
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(url: &str) -> String {
        format!("`{MARK}{url}`")
    }

    #[test]
    fn marks_a_prose_link_to_a_file() {
        let source = "See [the guide](./Guide.md) now.";
        assert_eq!(
            marked(source),
            format!("See [the guide](./Guide.md){} now.", mark("./Guide.md"))
        );
    }

    #[test]
    fn leaves_code_links_web_links_images_and_code_alone() {
        for source in [
            "[`src/main.rs`](src/main.rs:12)",
            "[site](https://example.com)",
            "![shot](shot.png)",
            "`[a](b.md)`",
            "```\n[a](b.md)\n```\n",
            "no links here",
        ] {
            assert_eq!(marked(source), source, "{source}");
        }
    }

    #[test]
    fn keeps_the_url_without_its_title() {
        assert_eq!(
            marked("[notes](notes.md \"Notes\")"),
            format!("[notes](notes.md \"Notes\"){}", mark("notes.md"))
        );
    }
}
