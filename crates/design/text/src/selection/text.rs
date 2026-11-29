//! Words in text, as a double click takes them.

// Rust guideline compliant 2026-10-09

use std::ops::Range;

/// The word around byte `at` of `text`, or the run of blanks or of punctuation it is in, within
/// its line: what a double click takes in the chat, the fields and the terminal alike.
#[must_use]
pub fn word_at(text: &str, at: usize) -> Range<usize> {
    let kind = |c: char| {
        if c.is_alphanumeric() || c == '_' {
            0
        } else if c.is_whitespace() {
            1
        } else {
            2
        }
    };
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let (before, after) = text.split_at(at);
    // Between two runs, the press belongs to the one after it, unless it is a line's end.
    let Some(here) = after
        .chars()
        .next()
        .filter(|c| *c != '\n')
        .or_else(|| before.chars().next_back().filter(|c| *c != '\n'))
    else {
        return at..at;
    };
    let here = kind(here);
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| kind(*c) == here && *c != '\n')
        .last()
        .map_or(before.len(), |(i, _)| i);
    let end = after
        .char_indices()
        .find(|(_, c)| kind(*c) != here || *c == '\n')
        .map_or(text.len(), |(i, _)| before.len() + i);
    start..end
}

#[cfg(test)]
mod tests {
    use super::word_at;

    #[test]
    fn a_double_click_marks_the_word_under_it() {
        let text = "hello, big_world\nnext";
        assert_eq!(word_at(text, 1), 0..5);
        assert_eq!(word_at(text, 9), 7..16);
        assert_eq!(word_at(text, 5), 5..6);
        // At a line's end the press belongs to the word before it.
        assert_eq!(word_at(text, 16), 7..16);
        assert_eq!(word_at(text, 17), 17..21);
    }

    #[test]
    fn word_at_stays_on_char_boundaries() {
        let text = "héllo wörld";
        let range = word_at(text, 2);
        assert_eq!(&text[range], "héllo");
        assert_eq!(word_at("", 3), 0..0);
    }
}
