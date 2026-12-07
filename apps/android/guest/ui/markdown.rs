use std::cell::RefCell;
use std::collections::HashMap;
use std::mem;
use std::sync::Arc;

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_design_theme::{fs_sm, fs_xs, radius_sm, theme};
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::ui::{Ui as _, col, color, row, scroll, text};

const BOLD: u32 = 1;
const ITALIC: u32 = 2;
const CODE: u32 = 4;
const LINK: u32 = 8;
const STRIKE: u32 = 16;
const SCALE: u32 = 64;
const MUTED: u32 = 128;
const QUOTE: u32 = 256;
const MARGIN: u32 = 512;

const H1_SCALE: u32 = 125;
const H2_SCALE: u32 = 112;
const GAP_SCALE: u32 = 45;
const LIST_STEP_DP: u32 = 16;
const CACHE_LIMIT: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
struct StyledRun {
    start: usize,
    end: usize,
    style: u32,
    arg1: u32,
    arg2: u32,
    url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RichText {
    text: String,
    runs_prop: String,
    links_prop: String,
    plain_chars: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct TableData {
    alignments: Vec<Alignment>,
    headers: Vec<RichText>,
    rows: Vec<Vec<RichText>>,
}

#[derive(Debug, Clone, PartialEq)]
enum Block {
    Document(RichText),
    Code { lang: Option<String>, code: String },
    Table(TableData),
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ParaKind {
    Paragraph,
    Heading(u8),
    Item { marker: String, depth: usize },
}

struct OpenPara {
    kind: ParaKind,
    quote_depth: usize,
    text: String,
    len: usize,
    runs: Vec<StyledRun>,
}

struct DocAcc {
    text: String,
    len: usize,
    block_runs: Vec<StyledRun>,
    inline_runs: Vec<StyledRun>,
    last_was_item: bool,
    last_quote_depth: usize,
}

impl DocAcc {
    fn new() -> Self {
        Self {
            text: String::new(),
            len: 0,
            block_runs: Vec::new(),
            inline_runs: Vec::new(),
            last_was_item: false,
            last_quote_depth: 0,
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn push_str(&mut self, s: &str) {
        self.text.push_str(s);
        self.len += s.encode_utf16().count();
    }

    fn push_para(&mut self, mut para: OpenPara) {
        let trimmed = para.text.trim_end();
        if trimmed.trim_start().is_empty() {
            return;
        }
        let kept = trimmed.encode_utf16().count();
        para.text.truncate(trimmed.len());
        para.runs.retain_mut(|run| {
            run.end = run.end.min(kept);
            run.start < run.end
        });

        let is_item = matches!(para.kind, ParaKind::Item { .. });
        if !self.text.is_empty() {
            if self.last_was_item && is_item && self.last_quote_depth == para.quote_depth {
                self.push_str("\n");
            } else {
                self.push_str("\n");
                let gap_start = self.len;
                self.push_str("\n");
                let gap_end = self.len;
                let shared_quote = self.last_quote_depth.min(para.quote_depth).min(3);
                for _ in 0..shared_quote {
                    self.block_runs.push(StyledRun {
                        start: gap_start,
                        end: gap_end,
                        style: QUOTE,
                        arg1: 0,
                        arg2: 0,
                        url: None,
                    });
                }
                self.block_runs.push(StyledRun {
                    start: gap_start,
                    end: gap_end,
                    style: SCALE,
                    arg1: GAP_SCALE,
                    arg2: 0,
                    url: None,
                });
            }
        }

        let para_start = self.len;
        if let ParaKind::Item { marker, .. } = &para.kind {
            self.push_str(marker);
            self.push_str(" ");
            let marker_end = self.len;
            self.block_runs.push(StyledRun {
                start: para_start,
                end: marker_end,
                style: MUTED,
                arg1: 0,
                arg2: 0,
                url: None,
            });
        }

        let body_offset = self.len;
        self.push_str(&para.text);
        let para_end = self.len;

        let quote_levels = para.quote_depth.min(3);
        for _ in 0..quote_levels {
            self.block_runs.push(StyledRun {
                start: para_start,
                end: para_end,
                style: QUOTE,
                arg1: 0,
                arg2: 0,
                url: None,
            });
        }
        if quote_levels > 0 {
            self.block_runs.push(StyledRun {
                start: para_start,
                end: para_end,
                style: MUTED,
                arg1: 0,
                arg2: 0,
                url: None,
            });
        }

        match &para.kind {
            ParaKind::Heading(level) => {
                self.block_runs.push(StyledRun {
                    start: para_start,
                    end: para_end,
                    style: BOLD,
                    arg1: 0,
                    arg2: 0,
                    url: None,
                });
                let scale = match level {
                    1 => Some(H1_SCALE),
                    2 => Some(H2_SCALE),
                    _ => None,
                };
                if let Some(scale) = scale {
                    self.block_runs.push(StyledRun {
                        start: para_start,
                        end: para_end,
                        style: SCALE,
                        arg1: scale,
                        arg2: 0,
                        url: None,
                    });
                }
            }
            ParaKind::Item { marker, depth } => {
                let first_dp = u32::try_from((*depth).min(5)).unwrap_or(5) * LIST_STEP_DP;
                let marker_chars = u32::try_from(marker.chars().count()).unwrap_or(8);
                let marker_dp = ((marker_chars + 1) * 7).clamp(16, 36);
                self.block_runs.push(StyledRun {
                    start: para_start,
                    end: para_end,
                    style: MARGIN,
                    arg1: first_dp,
                    arg2: first_dp + marker_dp,
                    url: None,
                });
            }
            ParaKind::Paragraph => {}
        }

        let mut merged_inline = para.runs;
        append_autolinks(&para.text, &mut merged_inline);
        for mut run in merged_inline {
            run.start += body_offset;
            run.end += body_offset;
            self.inline_runs.push(run);
        }

        self.last_was_item = is_item;
        self.last_quote_depth = para.quote_depth;
    }

    fn finish(self) -> RichText {
        let mut all = self.block_runs;
        all.extend(self.inline_runs);
        encode_rich(self.text, all)
    }
}

fn encode_rich(text: String, runs: Vec<StyledRun>) -> RichText {
    let plain_chars = text.chars().count();
    let mut encoded = Vec::with_capacity(runs.len());
    let mut links = Vec::new();
    for run in runs {
        if run.start >= run.end {
            continue;
        }
        if run.style == SCALE {
            encoded.push(format!("{},{},{},{}", run.start, run.end, SCALE, run.arg1));
        } else if run.style == MARGIN {
            encoded.push(format!(
                "{},{},{},{},{}",
                run.start, run.end, MARGIN, run.arg1, run.arg2
            ));
        } else {
            encoded.push(format!("{},{},{}", run.start, run.end, run.style));
        }
        if run.style & LINK != 0 {
            links.push(run.url.unwrap_or_default());
        }
    }
    RichText {
        text,
        runs_prop: encoded.join(";"),
        links_prop: links.join("\n"),
        plain_chars,
    }
}

pub(crate) fn is_openable_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:")
}

pub(crate) fn web_url_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut word_start: Option<usize> = None;
    for (ix, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (ch.is_whitespace(), word_start) {
            (false, None) => word_start = Some(ix),
            (true, Some(start)) => {
                word_start = None;
                let mut raw = &text[start..ix];
                while let Some(last) = raw.chars().next_back() {
                    if ".,!?;:".contains(last) {
                        raw = &raw[..raw.len() - last.len_utf8()];
                    } else if last == ')' && raw.matches(')').count() > raw.matches('(').count() {
                        raw = &raw[..raw.len() - 1];
                    } else {
                        break;
                    }
                }
                if (raw.starts_with("https://") || raw.starts_with("http://"))
                    && raw.len() > "http://a".len()
                    && !raw.contains(['<', '>'])
                {
                    out.push((start, start + raw.len()));
                }
            }
            _ => {}
        }
    }
    out
}

fn append_autolinks(text: &str, runs: &mut Vec<StyledRun>) {
    for (byte_start, byte_end) in web_url_ranges(text) {
        let start = text[..byte_start].encode_utf16().count();
        let end = start + text[byte_start..byte_end].encode_utf16().count();
        let overlaps = runs
            .iter()
            .any(|r| (r.style & (CODE | LINK)) != 0 && r.start < end && r.end > start);
        if !overlaps {
            runs.push(StyledRun {
                start,
                end,
                style: LINK,
                arg1: 0,
                arg2: 0,
                url: Some(text[byte_start..byte_end].to_owned()),
            });
        }
    }
}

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

fn parse_blocks(source: &str) -> Vec<Block> {
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut builder = Builder::new();
    for event in Parser::new_ext(source, options) {
        builder.event(event);
    }
    builder.flush_doc();
    builder.blocks
}

fn parse_inline(source: &str) -> RichText {
    let options =
        Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut text = String::new();
    let mut len = 0usize;
    let mut runs: Vec<StyledRun> = Vec::new();
    let mut bold = 0usize;
    let mut italic = 0usize;
    let mut strike = 0usize;
    let mut links: Vec<(usize, String)> = Vec::new();
    let mut need_break = false;

    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => strike += 1,
            Event::End(TagEnd::Strikethrough) => strike = strike.saturating_sub(1),
            Event::Start(Tag::Link { dest_url, .. }) => {
                links.push((len, dest_url.to_string()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((start, url)) = links.pop()
                    && is_openable_url(&url)
                    && len > start
                {
                    runs.push(StyledRun {
                        start,
                        end: len,
                        style: LINK,
                        arg1: 0,
                        arg2: 0,
                        url: Some(url),
                    });
                }
            }
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::Item) => {
                if need_break && !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n');
                    len += 1;
                }
                need_break = false;
            }
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item) => {
                need_break = true;
            }
            Event::Code(piece) => {
                let mut style = CODE;
                if bold > 0 {
                    style |= BOLD;
                }
                if italic > 0 {
                    style |= ITALIC;
                }
                if strike > 0 {
                    style |= STRIKE;
                }
                let start = len;
                text.push_str(&piece);
                len += piece.encode_utf16().count();
                if len > start {
                    runs.push(StyledRun {
                        start,
                        end: len,
                        style,
                        arg1: 0,
                        arg2: 0,
                        url: None,
                    });
                }
            }
            Event::Text(piece) | Event::Html(piece) | Event::InlineHtml(piece) => {
                let mut style = 0;
                if bold > 0 {
                    style |= BOLD;
                }
                if italic > 0 {
                    style |= ITALIC;
                }
                if strike > 0 {
                    style |= STRIKE;
                }
                let start = len;
                text.push_str(&piece);
                len += piece.encode_utf16().count();
                if style != 0 && len > start {
                    match runs.last_mut() {
                        Some(last)
                            if last.end == start && last.style == style && last.url.is_none() =>
                        {
                            last.end = len;
                        }
                        _ => runs.push(StyledRun {
                            start,
                            end: len,
                            style,
                            arg1: 0,
                            arg2: 0,
                            url: None,
                        }),
                    }
                }
            }
            Event::SoftBreak => {
                text.push(' ');
                len += 1;
            }
            Event::HardBreak => {
                text.push('\n');
                len += 1;
            }
            _ => {}
        }
    }

    let trimmed = text.trim_end();
    let kept = trimmed.encode_utf16().count();
    text.truncate(trimmed.len());
    runs.retain_mut(|run| {
        run.end = run.end.min(kept);
        run.start < run.end
    });
    append_autolinks(&text, &mut runs);
    encode_rich(text, runs)
}

thread_local! {
    static BLOCK_CACHE: RefCell<HashMap<String, Arc<Vec<Block>>>> = RefCell::new(HashMap::new());
    static INLINE_CACHE: RefCell<HashMap<String, Arc<RichText>>> = RefCell::new(HashMap::new());
}

fn cached_blocks(source: &str) -> Arc<Vec<Block>> {
    BLOCK_CACHE.with(|cache| {
        if let Some(hit) = cache.borrow().get(source) {
            return Arc::clone(hit);
        }
        let parsed = Arc::new(parse_blocks(source));
        let mut map = cache.borrow_mut();
        if map.len() >= CACHE_LIMIT {
            map.clear();
        }
        map.insert(source.to_owned(), Arc::clone(&parsed));
        parsed
    })
}

fn cached_inline(source: &str) -> Arc<RichText> {
    INLINE_CACHE.with(|cache| {
        if let Some(hit) = cache.borrow().get(source) {
            return Arc::clone(hit);
        }
        let parsed = Arc::new(parse_inline(source));
        let mut map = cache.borrow_mut();
        if map.len() >= CACHE_LIMIT {
            map.clear();
        }
        map.insert(source.to_owned(), Arc::clone(&parsed));
        parsed
    })
}

fn rich_text_element(
    rich: &RichText,
    size: f32,
    fg: Hsla,
    bold: bool,
    selectable: bool,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let mut el = text(rich.text.clone()).size(size).fg(fg);
    if bold {
        el = el.bold();
    }
    if selectable {
        el = el.prop("selectable", true);
    }
    if !rich.runs_prop.is_empty() {
        el = el
            .prop("runs", rich.runs_prop.clone())
            .prop("links", rich.links_prop.clone())
            .prop("link_color", color(t.accent_text))
            .prop("code_background", color(t.text.opacity(0.11)))
            .prop("muted_color", color(t.text_muted))
            .prop("quote_color", color(t.border_strong));
    }
    el
}

fn align_prop(alignment: Alignment) -> &'static str {
    match alignment {
        Alignment::Center => "center",
        Alignment::Right => "end",
        Alignment::None | Alignment::Left => "start",
    }
}

fn render_table(table: &TableData, selectable: bool, cx: &App) -> Element {
    let t = theme(cx);
    let cols = table
        .headers
        .len()
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
    if cols == 0 {
        return col();
    }
    let mut widths = vec![68.0_f32; cols];
    for (c, cell) in table.headers.iter().enumerate() {
        if let Some(w) = widths.get_mut(c) {
            let chars = f32::from(u16::try_from(cell.plain_chars.min(200)).unwrap_or(200));
            *w = w.max((chars * 8.5 + 24.0).clamp(68.0, 220.0));
        }
    }
    for row_cells in &table.rows {
        for (c, cell) in row_cells.iter().enumerate() {
            if let Some(w) = widths.get_mut(c) {
                let chars = f32::from(u16::try_from(cell.plain_chars.min(200)).unwrap_or(200));
                *w = w.max((chars * 8.5 + 24.0).clamp(68.0, 220.0));
            }
        }
    }
    let mut grid = col().bg(t.bg_editor).radius(radius_sm()).clip();
    if !table.headers.is_empty() {
        let mut head = row().bg(t.bg_panel).align("start");
        for (c, &w) in widths.iter().enumerate() {
            let align = table.alignments.get(c).copied().unwrap_or(Alignment::None);
            let cell_el = match table.headers.get(c) {
                Some(cell) => rich_text_element(cell, fs_sm(), t.text, true, selectable, cx)
                    .prop("text_align", align_prop(align)),
                None => text("").size(fs_sm()),
            };
            head = head.with_child(col().w(w).pad_h(10.0).pad_v(8.0).with_child(cell_el));
        }
        grid = grid.with_child(head);
    }
    for (r, row_cells) in table.rows.iter().enumerate() {
        let mut line = row().align("start");
        if r % 2 == 1 {
            line = line.bg(t.bg_hover);
        }
        for (c, &w) in widths.iter().enumerate() {
            let align = table.alignments.get(c).copied().unwrap_or(Alignment::None);
            let cell_el = match row_cells.get(c) {
                Some(cell) => rich_text_element(cell, fs_sm(), t.text, false, selectable, cx)
                    .prop("text_align", align_prop(align)),
                None => text("").size(fs_sm()),
            };
            line = line.with_child(col().w(w).pad_h(10.0).pad_v(7.0).with_child(cell_el));
        }
        grid = grid.with_child(line);
    }
    scroll()
        .prop("axis", "horizontal")
        .prop("grow", 0.0_f32)
        .with_child(grid)
}

pub(crate) fn blocks(
    source: &str,
    size: f32,
    fg: Hsla,
    selectable: bool,
    cx: &App,
) -> Vec<Element> {
    let t = theme(cx);
    cached_blocks(source)
        .iter()
        .map(|block| match block {
            Block::Document(doc) => rich_text_element(doc, size, fg, false, selectable, cx),
            Block::Code { lang, code } => {
                let mut panel = col().bg(t.bg_editor).radius(radius_sm()).pad(12.0).gap(6.0);
                if let Some(lang) = lang {
                    panel = panel.with_child(text(lang.clone()).size(fs_xs()).fg(t.text_subtle));
                }
                let mut code_el = text(code.clone())
                    .prop("font_family", "mono")
                    .size(fs_sm())
                    .fg(t.text);
                if selectable {
                    code_el = code_el.prop("selectable", true);
                }
                panel.with_child(
                    scroll()
                        .prop("axis", "horizontal")
                        .prop("grow", 0.0_f32)
                        .with_child(code_el),
                )
            }
            Block::Table(table) => render_table(table, selectable, cx),
            Block::Rule => col()
                .pad_v(4.0)
                .with_child(col().h(1.0).fill_w().bg(t.border)),
        })
        .collect()
}

pub(crate) fn inline(
    source: &str,
    size: f32,
    fg: Hsla,
    bold: bool,
    selectable: bool,
    cx: &App,
) -> Element {
    let rich = cached_inline(source);
    rich_text_element(&rich, size, fg, bold, selectable, cx)
}
