//! Cutting a long text into parts a list can lay out one at a time.

// Rust guideline compliant 2026-10-09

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
                            parts.push(from..range.start);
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
    parts.push(from..text.len());
    parts
}
