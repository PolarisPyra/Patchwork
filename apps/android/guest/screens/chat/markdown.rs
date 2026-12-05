//! Turns an agent's Markdown into blocks of styled text that Android's text views draw.
//!
//! Inline styles go as runs over the block's text, counted in UTF-16 units as Java counts them,
//! and code blocks stand apart so they can sit on their own surface in a fixed-width face.

// Rust guideline compliant 2026-10-09

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Bold text.
pub(crate) const BOLD: u8 = 1;
/// Italic text.
pub(crate) const ITALIC: u8 = 2;
/// Inline code.
pub(crate) const CODE: u8 = 4;
/// A link, which takes the next address of the block's links.
pub(crate) const LINK: u8 = 8;
/// Struck-through text.
pub(crate) const STRIKE: u8 = 16;

/// A style over part of a block's text, from `start` to `end` in UTF-16 units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) style: u8,
}

/// What kind of text a block holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A paragraph.
    Paragraph,
    /// A heading, at level 1 to 6.
    Heading(u8),
    /// A list item, after `marker` such as `•` or `2.`, nested `depth` lists deep.
    Item { marker: String, depth: usize },
}

/// A block of text with its styles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prose {
    pub(crate) kind: Kind,
    /// Whether it is quoted.
    pub(crate) quote: bool,
    pub(crate) text: String,
    pub(crate) runs: Vec<Run>,
    /// The addresses of its links, in the order of their runs.
    pub(crate) links: Vec<String>,
}

impl Prose {
    /// The runs as Java reads them: `start,end,style` joined by `;`.
    pub(crate) fn runs_prop(&self) -> String {
        self.runs
            .iter()
            .map(|run| format!("{},{},{}", run.start, run.end, run.style))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// The link addresses as Java reads them: one per line.
    pub(crate) fn links_prop(&self) -> String {
        self.links.join("\n")
    }
}

/// One block of a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    /// Styled text.
    Prose(Prose),
    /// A code block's text.
    Code(String),
}

/// The block being filled.
struct Open {
    prose: Prose,
    len: usize,
}

struct Builder {
    blocks: Vec<Block>,
    open: Option<Open>,
    heading: Option<u8>,
    quote: usize,
    lists: Vec<Option<u64>>,
    marker: Option<String>,
    bold: usize,
    italic: usize,
    strike: usize,
    links: Vec<(usize, String)>,
    code: Option<String>,
}

impl Builder {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            open: None,
            heading: None,
            quote: 0,
            lists: Vec::new(),
            marker: None,
            bold: 0,
            italic: 0,
            strike: 0,
            links: Vec::new(),
            code: None,
        }
    }

    fn style(&self) -> u8 {
        let mut style = 0;
        if self.bold > 0 {
            style |= BOLD;
        }
        if self.italic > 0 {
            style |= ITALIC;
        }
        if self.strike > 0 {
            style |= STRIKE;
        }
        style
    }

    fn open(&mut self) -> &mut Open {
        let kind = if let Some(level) = self.heading {
            Kind::Heading(level)
        } else if let Some(marker) = self.marker.take() {
            Kind::Item {
                marker,
                depth: self.lists.len().saturating_sub(1),
            }
        } else {
            Kind::Paragraph
        };
        let quote = self.quote > 0;
        self.open.get_or_insert_with(|| Open {
            prose: Prose {
                kind,
                quote,
                text: String::new(),
                runs: Vec::new(),
                links: Vec::new(),
            },
            len: 0,
        })
    }

    fn push(&mut self, text: &str, extra: u8) {
        if text.is_empty() {
            return;
        }
        let style = self.style() | extra;
        let open = self.open();
        let start = open.len;
        open.len += text.encode_utf16().count();
        open.prose.text.push_str(text);
        if style == 0 {
            return;
        }
        let end = open.len;
        match open.prose.runs.last_mut() {
            Some(last) if last.end == start && last.style == style => last.end = end,
            _ => open.prose.runs.push(Run { start, end, style }),
        }
    }

    fn flush(&mut self) {
        let Some(open) = self.open.take() else {
            return;
        };
        let mut prose = open.prose;
        let trimmed = prose.text.trim_end();
        if trimmed.trim_start().is_empty() {
            return;
        }
        let kept = trimmed.encode_utf16().count();
        prose.text.truncate(trimmed.len());
        prose.runs.retain_mut(|run| {
            run.end = run.end.min(kept);
            run.start < run.end
        });
        let mut links = prose.links.into_iter();
        let mut kept_links = Vec::new();
        for run in &prose.runs {
            if run.style & LINK != 0 {
                kept_links.extend(links.next());
            }
        }
        prose.links = kept_links;
        self.blocks.push(Block::Prose(prose));
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                if self.marker.is_none() && self.open.is_some() {
                    self.flush();
                }
            }
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(level_of(level));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::CodeBlock(_) => {
                self.flush();
                self.code = Some(String::new());
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let marker = format!("{number}.");
                        *number += 1;
                        marker
                    }
                    _ => "\u{2022}".to_string(),
                };
                self.marker = Some(marker);
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => {
                let at = self.open().len;
                self.links.push((at, dest_url.to_string()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some(code) = self.code.take() {
                    let code = code.trim_end_matches('\n').to_string();
                    if !code.trim().is_empty() {
                        self.blocks.push(Block::Code(code));
                    }
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                if let Some((start, url)) = self.links.pop() {
                    let open = self.open();
                    let end = open.len;
                    if end > start {
                        open.prose.runs.push(Run {
                            start,
                            end,
                            style: LINK,
                        });
                        open.prose.links.push(url);
                    }
                }
            }
            _ => {}
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Code(text) => self.push(&text, CODE),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                if let Some(code) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.push(&text, 0);
                }
            }
            Event::SoftBreak => self.push(" ", 0),
            Event::HardBreak => self.push("\n", 0),
            Event::Rule => self.flush(),
            _ => {}
        }
    }
}

fn level_of(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// The blocks of Markdown `source`.
pub(crate) fn blocks(source: &str) -> Vec<Block> {
    let mut builder = Builder::new();
    for event in Parser::new_ext(source, Options::ENABLE_STRIKETHROUGH) {
        builder.event(event);
    }
    builder.flush();
    builder.blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose(block: &Block) -> &Prose {
        match block {
            Block::Prose(prose) => prose,
            Block::Code(code) => panic!("expected prose, got code {code:?}"),
        }
    }

    #[test]
    fn paragraphs_stand_apart_and_soft_breaks_become_spaces() {
        let out = blocks("one\ntwo\n\nthree");
        assert_eq!(out.len(), 2);
        assert_eq!(prose(&out[0]).text, "one two");
        assert_eq!(prose(&out[1]).text, "three");
        assert_eq!(prose(&out[0]).kind, Kind::Paragraph);
    }

    #[test]
    fn inline_styles_become_runs() {
        let out = blocks("a **b** *c* `d` ~~e~~");
        let p = prose(&out[0]);
        assert_eq!(p.text, "a b c d e");
        assert_eq!(
            p.runs,
            vec![
                Run {
                    start: 2,
                    end: 3,
                    style: BOLD
                },
                Run {
                    start: 4,
                    end: 5,
                    style: ITALIC
                },
                Run {
                    start: 6,
                    end: 7,
                    style: CODE
                },
                Run {
                    start: 8,
                    end: 9,
                    style: STRIKE
                },
            ]
        );
        assert_eq!(p.runs_prop(), "2,3,1;4,5,2;6,7,4;8,9,16");
    }

    #[test]
    fn nested_styles_combine() {
        let p = blocks("***both***");
        assert_eq!(
            prose(&p[0]).runs,
            vec![Run {
                start: 0,
                end: 4,
                style: BOLD | ITALIC
            }]
        );
    }

    #[test]
    fn offsets_count_utf16_units() {
        let out = blocks("\u{1F600} **x** é *y*");
        let p = prose(&out[0]);
        assert_eq!(
            p.runs[0],
            Run {
                start: 3,
                end: 4,
                style: BOLD
            }
        );
        assert_eq!(
            p.runs[1],
            Run {
                start: 7,
                end: 8,
                style: ITALIC
            }
        );
    }

    #[test]
    fn links_take_a_run_and_an_address_in_order() {
        let out = blocks("see [one](https://a.dev) and [**two**](https://b.dev)");
        let p = prose(&out[0]);
        assert_eq!(p.text, "see one and two");
        assert_eq!(p.links, vec!["https://a.dev", "https://b.dev"]);
        let links: Vec<Run> = p
            .runs
            .iter()
            .copied()
            .filter(|r| r.style & LINK != 0)
            .collect();
        assert_eq!(
            links,
            vec![
                Run {
                    start: 4,
                    end: 7,
                    style: LINK
                },
                Run {
                    start: 12,
                    end: 15,
                    style: LINK
                },
            ]
        );
        assert_eq!(p.links_prop(), "https://a.dev\nhttps://b.dev");
    }

    #[test]
    fn headings_carry_their_level() {
        let out = blocks("# Title\n\n### Small");
        assert_eq!(prose(&out[0]).kind, Kind::Heading(1));
        assert_eq!(prose(&out[0]).text, "Title");
        assert_eq!(prose(&out[1]).kind, Kind::Heading(3));
    }

    #[test]
    fn lists_mark_each_item() {
        let out = blocks("- a\n- b\n\n3. c\n4. d\n   - e");
        let items: Vec<(String, String, usize)> = out
            .iter()
            .map(|b| {
                let p = prose(b);
                match &p.kind {
                    Kind::Item { marker, depth } => (marker.clone(), p.text.clone(), *depth),
                    other => panic!("expected an item, got {other:?}"),
                }
            })
            .collect();
        assert_eq!(
            items,
            vec![
                ("\u{2022}".to_string(), "a".to_string(), 0),
                ("\u{2022}".to_string(), "b".to_string(), 0),
                ("3.".to_string(), "c".to_string(), 0),
                ("4.".to_string(), "d".to_string(), 0),
                ("\u{2022}".to_string(), "e".to_string(), 1),
            ]
        );
    }

    #[test]
    fn loose_list_items_keep_their_marker() {
        let out = blocks("- a\n\n- b\n");
        assert_eq!(out.len(), 2);
        assert!(matches!(&prose(&out[1]).kind, Kind::Item { marker, .. } if marker == "\u{2022}"));
        assert_eq!(prose(&out[1]).text, "b");
    }

    #[test]
    fn quotes_are_marked() {
        let out = blocks("> said\n\nafter");
        assert!(prose(&out[0]).quote);
        assert!(!prose(&out[1]).quote);
    }

    #[test]
    fn code_blocks_stand_apart_without_their_last_newline() {
        let out = blocks("before\n\n```rust\nfn main() {}\n```\n\nafter");
        assert_eq!(out.len(), 3);
        assert_eq!(out[1], Block::Code("fn main() {}".to_string()));
        assert_eq!(prose(&out[2]).text, "after");
    }

    #[test]
    fn empty_source_has_no_blocks() {
        assert!(blocks("").is_empty());
        assert!(blocks("   \n\n").is_empty());
    }
}
