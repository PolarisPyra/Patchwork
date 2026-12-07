mod builder;
mod doc;
mod inline;
mod links;
mod render;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_ui::{fs_sm, fs_xs, radius_sm, theme};
use pulldown_cmark::Alignment;

use crate::ui::{Ui as _, col, scroll, text};

use self::builder::parse_blocks;
use self::inline::parse_inline;
pub(crate) use self::links::web_url_ranges;
use self::render::{render_table, rich_text_element};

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
