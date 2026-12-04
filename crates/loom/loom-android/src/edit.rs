//! Turning the keyboard's copy of a field into edits on GPUI's: the one span that changed.

// Rust guideline compliant 2026-10-09

use std::ops::Range;

/// One replacement that turns a text into another, in UTF-16 code units.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Splice {
    /// The span of the old text to replace.
    pub(crate) old: Range<usize>,
    /// The span of the new text that replaces it.
    pub(crate) new: Range<usize>,
}

/// Finds the single span that differs between `old` and `new`, or `None` when they are equal.
///
/// The span keeps everything the two share at the start and at the end, so typing a letter
/// replaces nothing but an empty span at the caret, and a keyboard swapping a misspelled word for
/// its correction replaces just that word. It never cuts a surrogate pair in two, so both spans
/// hold whole characters.
pub(crate) fn splice(old: &[u16], new: &[u16]) -> Option<Splice> {
    if old == new {
        return None;
    }
    let mut prefix = old
        .iter()
        .zip(new)
        .take_while(|(old, new)| old == new)
        .count();
    if prefix > 0 && is_high_surrogate(old[prefix - 1]) {
        prefix -= 1;
    }
    let most = old.len().min(new.len()) - prefix;
    let mut suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(most)
        .take_while(|(old, new)| old == new)
        .count();
    if suffix > 0 && is_low_surrogate(old[old.len() - suffix]) {
        suffix -= 1;
    }
    Some(Splice {
        old: prefix..old.len() - suffix,
        new: prefix..new.len() - suffix,
    })
}

fn is_high_surrogate(unit: u16) -> bool {
    (0xD800..0xDC00).contains(&unit)
}

fn is_low_surrogate(unit: u16) -> bool {
    (0xDC00..0xE000).contains(&unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// Applies the splice from `old` to `new` to `old`, as GPUI's field would.
    fn apply(old: &str, new: &str) -> Option<(Range<usize>, String)> {
        let (old, new) = (utf16(old), utf16(new));
        let splice = splice(&old, &new)?;
        let text = String::from_utf16(&new[splice.new.clone()]).expect("whole characters");
        let mut result = old.clone();
        result.splice(splice.old.clone(), text.encode_utf16());
        assert_eq!(result, new, "the splice rebuilds the new text");
        Some((splice.old, text))
    }

    #[test]
    fn equal_texts_need_no_edit() {
        assert_eq!(apply("same", "same"), None);
        assert_eq!(apply("", ""), None);
    }

    #[test]
    fn typing_inserts_at_the_caret() {
        assert_eq!(apply("helo", "hello"), Some((3..3, "l".into())));
        assert_eq!(apply("", "a"), Some((0..0, "a".into())));
        assert_eq!(apply("ab", "abc"), Some((2..2, "c".into())));
    }

    #[test]
    fn deleting_removes_only_what_went() {
        assert_eq!(apply("hello", "helo"), Some((3..4, String::new())));
        assert_eq!(apply("abc", ""), Some((0..3, String::new())));
    }

    #[test]
    fn a_correction_replaces_the_word() {
        assert_eq!(
            apply("I recieve it", "I receive it"),
            Some((5..7, "ei".into()))
        );
        assert_eq!(apply("teh ", "the "), Some((1..3, "he".into())));
    }

    #[test]
    fn a_repeated_letter_resolves_to_one_insert() {
        assert_eq!(apply("aa", "aaa"), Some((2..2, "a".into())));
    }

    #[test]
    fn surrogate_pairs_stay_whole() {
        // 😀 and 😃 share their high surrogate, so the prefix must not take it alone.
        assert_eq!(apply("a😀b", "a😃b"), Some((1..3, "😃".into())));
        assert_eq!(apply("😀", "😀😀"), Some((2..2, "😀".into())));
        assert_eq!(apply("x😀", "x"), Some((1..3, String::new())));
        // Same low surrogate, different high: the suffix must not take the low half alone.
        let (grin, other) = ("\u{1F600}", "\u{1F200}");
        assert_eq!(utf16(grin)[1], utf16(other)[1]);
        assert_eq!(apply(grin, other), Some((0..2, other.into())));
    }
}
