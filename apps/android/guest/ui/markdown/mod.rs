mod builder;
mod doc;
mod inline;
mod links;
mod render;

use std::cell::RefCell;
use std::num::NonZeroUsize;
use std::sync::Arc;

use gpui::{App, Hsla};
use loom_core::Element;
use lru::LruCache;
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
pub(crate) const LINK: u32 = 8;
const STRIKE: u32 = 16;
const SCALE: u32 = 64;
/// A run drawn in the muted text color.
pub(crate) const MUTED: u32 = 128;
const QUOTE: u32 = 256;
const MARGIN: u32 = 512;

const H1_SCALE: u32 = 125;
const H2_SCALE: u32 = 112;
const GAP_SCALE: u32 = 45;
const LIST_STEP_DP: u32 = 16;
const CACHE_LIMIT: NonZeroUsize = NonZeroUsize::MIN.saturating_add(255);
const LIVE_CACHE_LIMIT: NonZeroUsize = NonZeroUsize::MIN.saturating_add(7);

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
    static BLOCK_CACHE: RefCell<LruCache<String, Arc<Vec<Block>>>> =
        RefCell::new(LruCache::new(CACHE_LIMIT));
    static LIVE_BLOCK_CACHE: RefCell<LruCache<String, Arc<Vec<Block>>>> =
        RefCell::new(LruCache::new(LIVE_CACHE_LIMIT));
    static INLINE_CACHE: RefCell<LruCache<String, Arc<RichText>>> =
        RefCell::new(LruCache::new(CACHE_LIMIT));
}

fn cached_blocks(source: &str, live: bool) -> Arc<Vec<Block>> {
    if live {
        if let Some(hit) = LIVE_BLOCK_CACHE.with(|cache| cache.borrow_mut().get(source).cloned()) {
            return hit;
        }
        let parsed = Arc::new(parse_blocks(source));
        LIVE_BLOCK_CACHE.with(|cache| {
            cache
                .borrow_mut()
                .put(source.to_owned(), Arc::clone(&parsed));
        });
        return parsed;
    }
    if let Some(hit) = BLOCK_CACHE.with(|cache| cache.borrow_mut().get(source).cloned()) {
        return hit;
    }
    // Reuse the final streaming snapshot if this block just finished streaming.
    let parsed = LIVE_BLOCK_CACHE
        .with(|cache| cache.borrow_mut().pop(source))
        .unwrap_or_else(|| Arc::new(parse_blocks(source)));
    BLOCK_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .put(source.to_owned(), Arc::clone(&parsed));
    });
    parsed
}

fn cached_inline(source: &str) -> Arc<RichText> {
    if let Some(hit) = INLINE_CACHE.with(|cache| cache.borrow_mut().get(source).cloned()) {
        return hit;
    }
    let parsed = Arc::new(parse_inline(source));
    INLINE_CACHE.with(|cache| {
        cache
            .borrow_mut()
            .put(source.to_owned(), Arc::clone(&parsed));
    });
    parsed
}

pub(crate) fn blocks(
    source: &str,
    size: f32,
    fg: Hsla,
    selectable: bool,
    live: bool,
    cx: &App,
) -> Vec<Element> {
    let t = theme(cx);
    cached_blocks(source, live)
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
            Block::Rule => col().h(12.0),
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
