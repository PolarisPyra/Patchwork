//! Cutting a long text into parts a list can lay out one at a time.

use std::ops::Range;

use pulldown_cmark::{Event, Options, Parser, Tag};

/// Where to cut a long text into parts of about `size` bytes or more, so each can be laid out on
/// its own.
///
/// Only between top-level blocks, and only after a paragraph, list, quote, table or code block,
/// so the parts stack as the whole text would. A text of `size` bytes or fewer is one part.
#[must_use]
pub fn parts_of(text: &str, size: usize) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    push_parts(text, 0, size, &mut parts);
    parts
}

/// Updates `parts` for `text` after more text was appended to its end, parsing only the last
/// part when its start is still a column-0 block boundary.
///
/// Falls back to [`parts_of`] when `parts` has fewer than two parts, `text` shrank, or the last
/// cut no longer sits directly after a newline.
pub fn extend_parts(text: &str, parts: &mut Vec<Range<usize>>, size: usize) {
    if let Some(last) = parts.last()
        && parts.len() >= 2
        && text.len() >= last.end
        && last.start > 0
        && last.start <= text.len()
        && text.is_char_boundary(last.start)
        && text.as_bytes()[last.start - 1] == b'\n'
    {
        if text.len() == last.end {
            return;
        }
        let tail_start = last.start;
        parts.pop();
        push_parts(&text[tail_start..], tail_start, size, parts);
        return;
    }
    parts.clear();
    push_parts(text, 0, size, parts);
}

fn push_parts(text: &str, offset: usize, size: usize, parts: &mut Vec<Range<usize>>) {
    let mut from = 0;
    if text.len() > size {
        let options =
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        let mut depth = 0usize;
        let mut cuttable = false;
        for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
            match event {
                Event::Start(tag) => {
                    if depth == 0 {
                        if cuttable && range.start - from >= size && !matches!(tag, Tag::HtmlBlock)
                        {
                            parts.push((offset + from)..(offset + range.start));
                            from = range.start;
                        }
                        cuttable = matches!(
                            tag,
                            Tag::Paragraph
                                | Tag::List(_)
                                | Tag::BlockQuote(_)
                                | Tag::Table(_)
                                | Tag::CodeBlock(_)
                        );
                    }
                    depth += 1;
                }
                Event::End(_) => depth = depth.saturating_sub(1),
                // A rule, or anything else between blocks.
                _ if depth == 0 => cuttable = false,
                _ => {}
            }
        }
    }
    parts.push((offset + from)..(offset + text.len()));
}
