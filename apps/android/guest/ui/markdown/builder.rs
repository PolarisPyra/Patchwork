use std::mem;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use super::doc::encode_rich;
use super::links::{append_autolinks, is_openable_url};
use super::{
    BOLD, Block, CODE, DocAcc, ITALIC, LINK, OpenPara, ParaKind, RichText, STRIKE, StyledRun,
    TableData,
};

struct TableAcc {
    alignments: Vec<Alignment>,
    headers: Vec<RichText>,
    rows: Vec<Vec<RichText>>,
    current_row: Vec<RichText>,
    in_head: bool,
    cell: Option<OpenPara>,
}

struct Builder {
    blocks: Vec<Block>,
    doc: DocAcc,
    open: Option<OpenPara>,
    heading: Option<u8>,
    quote: usize,
    lists: Vec<Option<u64>>,
    marker: Option<String>,
    bold: usize,
    italic: usize,
    strike: usize,
    links: Vec<(usize, String)>,
    code: Option<(Option<String>, String)>,
    table: Option<TableAcc>,
}

impl Builder {
    fn new() -> Self {
        Self {
            blocks: Vec::new(),
            doc: DocAcc::new(),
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
            table: None,
        }
    }

    fn inline_style(&self) -> u32 {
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

    fn open_para(&mut self) -> &mut OpenPara {
        if let Some(table) = &mut self.table
            && let Some(cell) = &mut table.cell
        {
            return cell;
        }
        let kind = if let Some(level) = self.heading {
            ParaKind::Heading(level)
        } else if let Some(marker) = self.marker.take() {
            ParaKind::Item {
                marker,
                depth: self.lists.len().saturating_sub(1),
            }
        } else {
            ParaKind::Paragraph
        };
        let quote_depth = self.quote;
        self.open.get_or_insert_with(|| OpenPara {
            kind,
            quote_depth,
            text: String::new(),
            len: 0,
            runs: Vec::new(),
        })
    }

    fn push(&mut self, piece: &str, extra: u32) {
        if piece.is_empty() {
            return;
        }
        let style = self.inline_style() | extra;
        let open = self.open_para();
        let start = open.len;
        open.len += piece.encode_utf16().count();
        open.text.push_str(piece);
        if style == 0 {
            return;
        }
        let end = open.len;
        match open.runs.last_mut() {
            Some(last) if last.end == start && last.style == style && last.url.is_none() => {
                last.end = end;
            }
            _ => open.runs.push(StyledRun {
                start,
                end,
                style,
                arg1: 0,
                arg2: 0,
                url: None,
            }),
        }
    }

    fn flush_para(&mut self) {
        if let Some(para) = self.open.take() {
            self.doc.push_para(para);
        }
    }

    fn flush_doc(&mut self) {
        self.flush_para();
        if !self.doc.is_empty() {
            let doc = mem::replace(&mut self.doc, DocAcc::new());
            self.blocks.push(Block::Document(doc.finish()));
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                if self.marker.is_none() && self.open.is_some() {
                    self.flush_para();
                }
            }
            Tag::Heading { level, .. } => {
                self.flush_para();
                self.heading = Some(level_of(level));
            }
            Tag::BlockQuote(_) => {
                self.flush_para();
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush_doc();
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(first) => {
                self.flush_para();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush_para();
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
            Tag::Table(alignments) => {
                self.flush_doc();
                self.table = Some(TableAcc {
                    alignments,
                    headers: Vec::new(),
                    rows: Vec::new(),
                    current_row: Vec::new(),
                    in_head: false,
                    cell: None,
                });
            }
            Tag::TableHead => {
                if let Some(table) = &mut self.table {
                    table.in_head = true;
                    table.current_row.clear();
                }
            }
            Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.current_row.clear();
                }
            }
            Tag::TableCell => {
                if let Some(table) = &mut self.table {
                    table.cell = Some(OpenPara {
                        kind: ParaKind::Paragraph,
                        quote_depth: 0,
                        text: String::new(),
                        len: 0,
                        runs: Vec::new(),
                    });
                }
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => {
                let at = self.open_para().len;
                self.links.push((at, dest_url.to_string()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Item => self.flush_para(),
            TagEnd::Heading(_) => {
                self.flush_para();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush_para();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((lang, code)) = self.code.take() {
                    if lang.as_deref() == Some("choices") {
                        return;
                    }
                    let code = code.trim_end_matches('\n').to_string();
                    if !code.trim().is_empty() {
                        self.blocks.push(Block::Code { lang, code });
                    }
                }
            }
            TagEnd::List(_) => {
                self.flush_para();
                self.lists.pop();
            }
            TagEnd::TableCell => {
                if let Some(table) = &mut self.table
                    && let Some(mut cell) = table.cell.take()
                {
                    let trimmed = cell.text.trim();
                    let lead_utf16 = cell.text.len().saturating_sub(cell.text.trim_start().len());
                    let lead_u16 = cell.text[..lead_utf16].encode_utf16().count();
                    let kept_u16 = trimmed.encode_utf16().count();
                    let mut runs = Vec::new();
                    for mut run in cell.runs {
                        if run.end <= lead_u16 {
                            continue;
                        }
                        run.start = run.start.saturating_sub(lead_u16);
                        run.end = run.end.saturating_sub(lead_u16).min(kept_u16);
                        if run.start < run.end {
                            runs.push(run);
                        }
                    }
                    let clean = trimmed.to_owned();
                    append_autolinks(&clean, &mut runs);
                    cell.text = clean;
                    table.current_row.push(encode_rich(cell.text, runs));
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.headers = mem::take(&mut table.current_row);
                    table.in_head = false;
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    let row = mem::take(&mut table.current_row);
                    if !row.is_empty() {
                        table.rows.push(row);
                    }
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take()
                    && (!table.headers.is_empty() || !table.rows.is_empty())
                {
                    self.blocks.push(Block::Table(TableData {
                        alignments: table.alignments,
                        headers: table.headers,
                        rows: table.rows,
                    }));
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                if let Some((start, url)) = self.links.pop()
                    && is_openable_url(&url)
                {
                    let open = self.open_para();
                    let end = open.len;
                    if end > start {
                        open.runs.push(StyledRun {
                            start,
                            end,
                            style: LINK,
                            arg1: 0,
                            arg2: 0,
                            url: Some(url),
                        });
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
            Event::Code(piece) => self.push(&piece, CODE),
            Event::Text(piece) | Event::Html(piece) | Event::InlineHtml(piece) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&piece);
                } else {
                    self.push(&piece, 0);
                }
            }
            Event::TaskListMarker(checked) => {
                let mark = if checked {
                    "\u{2713}".to_string()
                } else {
                    "\u{2610}".to_string()
                };
                if let Some(open) = &mut self.open {
                    if let ParaKind::Item { marker, .. } = &mut open.kind {
                        *marker = mark;
                    }
                } else if self.marker.is_some() {
                    self.marker = Some(mark);
                }
            }
            Event::SoftBreak => self.push(" ", 0),
            Event::HardBreak => self.push("\n", 0),
            Event::Rule => {
                self.flush_doc();
                self.blocks.push(Block::Rule);
            }
            _ => {}
        }
    }
}

pub(super) fn level_of(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

pub(super) fn parse_blocks(source: &str) -> Vec<Block> {
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut builder = Builder::new();
    for event in Parser::new_ext(source, options) {
        builder.event(event);
    }
    builder.flush_doc();
    builder.blocks
}
