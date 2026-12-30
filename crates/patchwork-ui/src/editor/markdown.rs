//! Markdown styled as it is typed: bold, italic, code, struck-through text and headings take
//! their look, and the marks that make them stay visible, dimmed, so the text is still what is
//! sent.

use std::ops::Range;
use std::rc::Rc;

use pulldown_cmark::{Event, Options, Parser, Tag};

use super::field::TextArea;
use crate::text::markdown::chip_spans;

pub(crate) const BOLD: u8 = 1;
pub(crate) const ITALIC: u8 = 1 << 1;
pub(crate) const CODE: u8 = 1 << 2;
pub(crate) const STRIKE: u8 = 1 << 3;
/// A mark that makes the style, such as `**` or `#`, drawn dimmed.
pub(crate) const MARK: u8 = 1 << 4;
/// A chip: a chat named with `#`, or with `chips` a `/goal`, `$skill`, `&agent` or `@path`.
/// Its sigil is kept in the [`KIND`] bits, by its place in [`SIGILS`].
pub(crate) const MENTION: u8 = 1 << 5;
/// The bits of a chip's flags that name its sigil.
pub(crate) const KIND: u8 = 0b111;
/// The sigils a chip starts with, by kind.
pub(crate) const SIGILS: [char; 5] = ['#', '/', '$', '&', '@'];
/// The kind of a file named as `@name`, drawn as its icon and name.
pub(crate) const FILE: u8 = 5;
/// The kind of a folder named as `@name/`, drawn as its icon and name.
pub(crate) const FOLDER: u8 = 6;
/// What a file's `@` is drawn as: room for its icon and a space, hidden, kept on the name's line.
pub(crate) const PAD: &str = "@\u{2007}";

/// The kind of a mention: a file or folder for `@name` or `@name/`, else a chat's chip.
fn mention_kind(mention: &str) -> u8 {
    match (mention.starts_with('@'), mention.ends_with('/')) {
        (true, true) => FOLDER,
        (true, false) => FILE,
        _ => 0,
    }
}

/// The kind of a chip that starts with `sigil`.
fn kind_of(sigil: char) -> u8 {
    match sigil {
        '/' => 1,
        '$' => 2,
        '&' => 3,
        '@' => 4,
        _ => 0,
    }
}

/// Where each of `mentions` stands in `text` as a word of its own.
fn mention_spans(text: &str, mentions: &[String]) -> Vec<Range<usize>> {
    let mut spans: Vec<Range<usize>> = Vec::new();
    for mention in mentions.iter().filter(|m| !m.is_empty()) {
        for (start, _) in text.match_indices(mention.as_str()) {
            let end = start + mention.len();
            let before = text[..start]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace);
            let after = text[end..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || ".,!?;:)".contains(c));
            if before && after && spans.iter().all(|s| s.end <= start || s.start >= end) {
                spans.push(start..end);
            }
        }
    }
    spans
}

/// The style of each byte of `text`, as a set of the flags above: its Markdown when `markdown`,
/// and each of `mentions` drawn as a chip, not as the heading its `#` would start. With
/// `chips`, `/goal`, `$skill`, `&agent` and `@path` are chips too.
pub(crate) fn styles(text: &str, mentions: &[String], markdown: bool, chips: bool) -> Vec<u8> {
    let mut spans: Vec<(Range<usize>, u8)> = mention_spans(text, mentions)
        .into_iter()
        .map(|span| {
            let kind = mention_kind(&text[span.clone()]);
            (span, kind)
        })
        .collect();
    if chips {
        let mut at = 0;
        for line in text.split_inclusive('\n') {
            for (range, sigil) in chip_spans(line) {
                let range = at + range.start..at + range.end;
                if spans
                    .iter()
                    .all(|(s, _)| s.end <= range.start || s.start >= range.end)
                {
                    spans.push((range, kind_of(sigil)));
                }
            }
            at += line.len();
        }
    }
    let masked;
    let parsed = if spans.is_empty() {
        text
    } else {
        let mut bytes = text.as_bytes().to_vec();
        for (span, _) in &spans {
            for b in &mut bytes[span.clone()] {
                if b.is_ascii_punctuation() {
                    *b = b'm';
                }
            }
        }
        masked = String::from_utf8(bytes).unwrap_or_else(|_| text.to_owned());
        masked.as_str()
    };
    let text = parsed;
    let mut flags = vec![0_u8; text.len()];
    let mut set = |range: Range<usize>, flag: u8| {
        let range = range.start.min(text.len())..range.end.min(text.len());
        for f in &mut flags[range] {
            *f |= flag;
        }
    };
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let events = Parser::new_ext(text, options)
        .into_offset_iter()
        .take_while(|_| markdown);
    for (event, range) in events {
        let source = &text[range.clone()];
        match event {
            Event::Start(Tag::Strong) => {
                set(range.clone(), BOLD);
                marks(source, range, 2, &mut set);
            }
            Event::Start(Tag::Emphasis) => {
                set(range.clone(), ITALIC);
                marks(source, range, 1, &mut set);
            }
            Event::Start(Tag::Strikethrough) => {
                set(range.clone(), STRIKE);
                let width = source.len() - source.trim_start_matches('~').len();
                marks(source, range, width, &mut set);
            }
            Event::Code(_) => {
                set(range.clone(), CODE);
                let width = source.len() - source.trim_start_matches('`').len();
                marks(source, range, width, &mut set);
            }
            Event::Start(Tag::CodeBlock(_)) => set(range, CODE),
            Event::Start(Tag::Heading { .. }) => {
                set(range.clone(), BOLD);
                let hashes = source.len() - source.trim_start_matches('#').len();
                set(range.start..range.start + hashes, MARK);
            }
            Event::Start(Tag::Item) => {
                set(range.start..range.start + item_marker(source), MARK);
            }
            Event::Start(Tag::BlockQuote(_)) => {
                let mut at = range.start;
                for line in source.split_inclusive('\n') {
                    let quote = line.len() - line.trim_start().trim_start_matches('>').len();
                    set(at..at + quote, MARK);
                    at += line.len();
                }
            }
            _ => {}
        }
    }
    for (span, kind) in spans {
        let (start, end) = (span.start, span.end);
        for f in &mut flags[span] {
            *f = MENTION | kind;
        }
        // A file's `@` is hidden, and its icon drawn in its place; a folder's `/` is left out.
        if kind >= FILE {
            flags[start] |= MARK;
        }
        if kind == FOLDER {
            flags[end - 1] |= MARK;
        }
    }
    flags
}

/// Dims the `width` bytes of marks at each end of `source`, which starts at `range.start`.
fn marks(source: &str, range: Range<usize>, width: usize, set: &mut impl FnMut(Range<usize>, u8)) {
    if source.len() >= width * 2 {
        set(range.start..range.start + width, MARK);
        set(range.end - width..range.end, MARK);
    }
}

/// How long a list item's bullet or number is, with the space after it.
fn item_marker(source: &str) -> usize {
    let digits = source.len()
        - source
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    let rest = &source[digits..];
    let marker = match rest.chars().next() {
        Some('.' | ')') if digits > 0 => digits + 1,
        Some('-' | '*' | '+') if digits == 0 => 1,
        _ => return 0,
    };
    let spaces = source[marker..].len() - source[marker..].trim_start_matches(' ').len();
    marker + spaces
}

impl TextArea {
    pub(crate) fn continue_list(&self) -> Option<(Range<usize>, String)> {
        if !self.markdown || self.marked.is_some() {
            return None;
        }
        let caret = self.caret()?;
        let line = self.line_at(caret);
        if caret != line.end {
            return None;
        }
        let source = &self.content[line.clone()];
        let item = source.trim_start();
        let indent = source.len() - item.len();
        let marker = item_marker(item);
        if marker == 0 || !item[..marker].ends_with(' ') {
            return None;
        }
        let start = line.start + indent;
        if !Parser::new(&self.content)
            .into_offset_iter()
            .any(|(event, range)| range.start == start && matches!(event, Event::Start(Tag::Item)))
        {
            return None;
        }
        let body = &item[marker..];
        let checkbox = ["[ ] ", "[x] ", "[X] "]
            .into_iter()
            .find_map(|prefix| body.strip_prefix(prefix));
        if checkbox.unwrap_or(body).trim().is_empty() {
            return Some((line, String::new()));
        }
        let bullet = &item[..marker];
        let digits = bullet.bytes().take_while(u8::is_ascii_digit).count();
        let next = if digits == 0 {
            bullet.to_owned()
        } else {
            let number = bullet[..digits].parse::<u32>().ok()?.checked_add(1)?;
            if number > 999_999_999 {
                return None;
            }
            format!("{number}{}", &bullet[digits..])
        };
        let check = if checkbox.is_some() { "[ ] " } else { "" };
        Some((
            caret..caret,
            format!("\n{}{next}{check}", &source[..indent]),
        ))
    }

    fn ensure_styled(&self) -> bool {
        if self.masked || self.content.is_empty() || !(self.markdown || self.chips) {
            return false;
        }
        let mut styled = self.styled.borrow_mut();
        if !styled.valid
            || styled.text != self.content
            || styled.markdown != self.markdown
            || styled.chips != self.chips
        {
            styled.text.clone_from(&self.content);
            styled.markdown = self.markdown;
            styled.chips = self.chips;
            styled.valid = true;
            styled.rev = styled.rev.wrapping_add(1);
            let flags = styles(&self.content, &self.mentions, self.markdown, self.chips);
            let hidden = MENTION | MARK;
            let places: Rc<[(usize, usize)]> = flags
                .iter()
                .enumerate()
                .filter(|(_, f)| **f & hidden == hidden && **f & KIND >= FILE)
                .map(|(i, _)| {
                    let len = if self.content.as_bytes()[i] == b'@' {
                        PAD.len()
                    } else {
                        0
                    };
                    (i, len)
                })
                .collect();
            let styles_rc: Rc<[u8]> = Rc::from(flags);
            let shown_styles = if places.is_empty() {
                Rc::clone(&styles_rc)
            } else {
                let mut shown = Vec::with_capacity(styles_rc.len() + places.len() * PAD.len());
                let mut at = 0;
                for &(pos, len) in places.iter() {
                    shown.extend_from_slice(&styles_rc[at..pos]);
                    shown.extend(std::iter::repeat_n(styles_rc[pos], len));
                    at = pos + 1;
                }
                shown.extend_from_slice(&styles_rc[at..]);
                Rc::from(shown)
            };
            styled.styles = styles_rc;
            styled.places = places;
            styled.shown_styles = shown_styles;
        }
        true
    }

    /// The style of each byte, when the field styles Markdown and has text to style.
    pub(crate) fn styles(&self) -> Option<Rc<[u8]>> {
        self.ensure_styled()
            .then(|| Rc::clone(&self.styled.borrow().styles))
    }

    /// Each hidden byte of a file's or folder's name, and how many bytes it is drawn as: its
    /// `@` as [`PAD`], a folder's `/` as none.
    pub(crate) fn places(&self) -> Rc<[(usize, usize)]> {
        if !self.ensure_styled() {
            return Rc::from([]);
        }
        Rc::clone(&self.styled.borrow().places)
    }

    /// The style of each byte of the drawn text and its revision, which [`Self::places`] makes
    /// differ from the content's.
    pub(crate) fn shown_styles_with_rev(&self) -> Option<(u64, Rc<[u8]>)> {
        if !self.ensure_styled() {
            return None;
        }
        let styled = self.styled.borrow();
        Some((styled.rev, Rc::clone(&styled.shown_styles)))
    }

    /// Sets the chats and files named in the text, as `# Title`, `@name` or `@name/`.
    ///
    /// A chat is drawn as a chip, a file or folder as its icon and name.
    pub fn set_mentions(&mut self, mentions: Vec<String>) {
        if self.mentions != mentions {
            self.mentions = mentions;
            self.styled.borrow_mut().valid = false;
        }
    }
}
