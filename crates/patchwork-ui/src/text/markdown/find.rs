//! Find in chat: where a needle is in a rendered text, and how its matches are marked.

// Rust guideline compliant 2026-10-09

use std::ops::Range;

use gpui::base::text::RangeHighlight;
use crate::Theme;

/// Where `needle` is in `text`, ignoring ASCII case, without overlaps.
///
/// `needle` is expected in lowercase already. A blank needle finds nothing.
#[must_use]
pub fn find_in(text: &str, needle: &str) -> Vec<Range<usize>> {
    if needle.trim().is_empty() {
        return Vec::new();
    }
    let haystack = text.to_ascii_lowercase();
    let mut at = 0;
    let mut found = Vec::new();
    while let Some(i) = haystack[at..].find(needle) {
        found.push(at + i..at + i + needle.len());
        at += i + needle.len();
    }
    found
}

/// The matches of a search in one text, by byte range of its rendered text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Every match in the text.
    pub ranges: Vec<Range<usize>>,
    /// The index in `ranges` of the match the find bar is on, if it is in this text.
    pub current: Option<usize>,
}

/// The highlights that mark `found`, the current match stronger than the rest.
pub(super) fn highlights(found: &Found, t: &Theme) -> Vec<RangeHighlight> {
    found
        .ranges
        .iter()
        .enumerate()
        .map(|(i, range)| {
            let background = if found.current == Some(i) {
                t.find_match_current()
            } else {
                t.find_match()
            };
            RangeHighlight::new(range.clone(), background)
        })
        .collect()
}
