//! Project parsed rows into a virtual list, keeping indices into the original patch for actions.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use gpui::{
    prelude::*, AnyElement, HighlightStyle, ListState, ListAlignment, StyledText, div, px, relative,
};
use patchwork_ui::{Theme, font_mono, fs_sm};
use super::parse::{Parsed, Row, Kind};
use super::toolbar::{count_in, find_in};

/// Maximum modified line pairs kept in the inline word/character diff cache for one diff.
const MAX_INLINE_CACHE_ENTRIES: usize = 4096;

type InlineRanges = (Vec<Range<usize>>, Vec<Range<usize>>);

#[derive(Default)]
struct InlineCache {
    unit: Option<DiffInlineUnit>,
    entries: HashMap<(usize, usize), InlineRanges>,
}

#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub(crate) enum DiffMode {
    Split,
    #[default]
    Unified,
}
#[derive(Copy, Clone, Eq, PartialEq)]
pub(crate) enum DiffInlineUnit {
    Word,
    Character,
}
#[derive(Clone, Copy)]
pub(super) enum Line {
    Single(usize, Option<usize>),
    Pair(Option<usize>, Option<usize>),
    Fold(usize),
}
pub(crate) struct DiffState {
    pub(super) mode: DiffMode,
    pub(super) context: Option<usize>,
    pub(super) unit: Option<DiffInlineUnit>,
    pub(super) lines: Vec<Line>,
    parsed: Option<Rc<Parsed>>,
    pub(super) list: ListState,
    changes: Vec<usize>,
    active: Option<usize>,
    pub(crate) find_lines: Vec<usize>,
    pub(crate) find_active: Option<usize>,
    find_query: Option<String>,
    find_total: usize,
    pub(super) widest_chars: usize,
    inline_cache: RefCell<InlineCache>,
}
impl DiffState {
    pub(crate) fn new(mode: DiffMode) -> Self {
        Self {
            mode,
            context: Some(3),
            unit: Some(DiffInlineUnit::Word),
            parsed: None,
            lines: Vec::new(),
            changes: Vec::new(),
            active: None,
            find_lines: Vec::new(),
            find_active: None,
            find_query: None,
            find_total: 0,
            widest_chars: 0,
            list: ListState::new(0, ListAlignment::Top, px(100.)),
            inline_cache: RefCell::new(InlineCache::default()),
        }
    }
    pub(crate) fn load(&mut self, parsed: Option<Rc<Parsed>>) {
        self.inline_cache.borrow_mut().entries.clear();
        self.parsed = parsed;
        self.rebuild();
    }
    pub(super) fn set_unit(&mut self, unit: Option<DiffInlineUnit>) {
        if self.unit != unit {
            self.unit = unit;
            let mut cache = self.inline_cache.borrow_mut();
            cache.entries.clear();
            cache.unit = unit;
        }
    }
    pub(crate) fn jump(&mut self, forward: bool) {
        let n = self.changes.len();
        if n == 0 {
            return;
        }
        let i = match self.active {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        self.active = Some(i);
        self.list.scroll_to_reveal_item(self.changes[i]);
    }
    pub(crate) fn update_find(&mut self, query: &str) -> usize {
        let query = query.trim();
        let Some(parsed) = &self.parsed else {
            self.find_lines.clear();
            self.find_active = None;
            self.find_query = None;
            self.find_total = 0;
            return 0;
        };
        if query.is_empty() {
            self.find_lines.clear();
            self.find_active = None;
            self.find_query = None;
            self.find_total = 0;
            return 0;
        }
        if self.find_query.as_deref() != Some(query) {
            self.find_lines.clear();
            let rows = &parsed.rows;
            let mut total = 0usize;
            for (line_ix, &line) in self.lines.iter().enumerate() {
                let line_hits = match line {
                    Line::Fold(_) => 0,
                    Line::Single(i, _) => count_in(&rows[i].text, query),
                    Line::Pair(left, right) => {
                        left.map_or(0, |i| count_in(&rows[i].text, query))
                            + right.map_or(0, |i| count_in(&rows[i].text, query))
                    }
                };
                if line_hits > 0 {
                    self.find_lines.push(line_ix);
                    total += line_hits;
                }
            }
            self.find_query = Some(query.to_owned());
            self.find_total = total;
        }
        if self.find_lines.is_empty() {
            self.find_active = None;
        } else if let Some(i) = self.find_active {
            self.find_active = Some(i.min(self.find_lines.len() - 1));
        }
        self.find_total
    }
    pub(crate) fn jump_find(&mut self, forward: bool) {
        let n = self.find_lines.len();
        if n == 0 {
            self.find_active = None;
            return;
        }
        let i = match self.find_active {
            Some(i) if forward => (i + 1) % n,
            Some(i) => (i + n - 1) % n,
            None if forward => 0,
            None => n - 1,
        };
        self.find_active = Some(i);
        self.list.scroll_to_reveal_item(self.find_lines[i]);
    }
    pub(super) fn rebuild(&mut self) {
        self.lines.clear();
        self.changes.clear();
        self.active = None;
        self.find_lines.clear();
        self.find_active = None;
        self.find_query = None;
        self.find_total = 0;
        self.widest_chars = 0;
        let Some(parsed) = &self.parsed else {
            self.list.reset(0);
            return;
        };
        let rows = &parsed.rows;
        self.widest_chars = rows
            .iter()
            .map(|r| r.text.chars().count())
            .max()
            .unwrap_or(0);
        let mut i = 0;
        while i < rows.len() {
            let start = i;
            match rows[i].kind {
                Kind::Hunk => {
                    self.changes.push(self.lines.len());
                    self.lines.push(Line::Single(i, None));
                    i += 1;
                }
                Kind::Ctx => {
                    while i < rows.len() && rows[i].kind == Kind::Ctx {
                        i += 1;
                    }
                    let n = self.context.unwrap_or(i - start);
                    if i - start > 2 * n {
                        self.lines
                            .extend((start..start + n).map(|j| Line::Single(j, None)));
                        self.lines.push(Line::Fold(i - start - 2 * n));
                        self.lines.extend((i - n..i).map(|j| Line::Single(j, None)));
                    } else {
                        self.lines.extend((start..i).map(|j| Line::Single(j, None)));
                    }
                }
                Kind::Del | Kind::Add => {
                    while i < rows.len() && rows[i].kind == Kind::Del {
                        i += 1;
                    }
                    let middle = i;
                    while i < rows.len() && rows[i].kind == Kind::Add {
                        i += 1;
                    }
                    let old = start..middle;
                    let new = middle..i;
                    if self.mode == DiffMode::Split {
                        for j in 0..old.len().max(new.len()) {
                            self.lines.push(Line::Pair(
                                (start + j < middle).then_some(start + j),
                                (middle + j < i).then_some(middle + j),
                            ));
                        }
                    } else {
                        self.lines.extend(
                            old.clone().enumerate().map(|(j, k)| {
                                Line::Single(k, (j < new.len()).then_some(middle + j))
                            }),
                        );
                        self.lines.extend(
                            new.enumerate().map(|(j, k)| {
                                Line::Single(k, (j < old.len()).then_some(start + j))
                            }),
                        );
                    }
                }
            }
        }
        self.list.reset(self.lines.len());
    }

    fn push_inline_highlights(
        &self,
        (row_idx, row): (usize, &Row),
        (peer_idx, peer): (usize, &Row),
        unit: DiffInlineUnit,
        found: &[Range<usize>],
        t: &Theme,
        spans: &mut Vec<(Range<usize>, HighlightStyle)>,
    ) {
        if row.text.len() + peer.text.len() >= 8192 {
            return;
        }
        let (key, del_text, add_text, is_add) = match row.kind {
            Kind::Del => (
                (row_idx, peer_idx),
                row.text.as_str(),
                peer.text.as_str(),
                false,
            ),
            Kind::Add => (
                (peer_idx, row_idx),
                peer.text.as_str(),
                row.text.as_str(),
                true,
            ),
            Kind::Hunk | Kind::Ctx => return,
        };
        let color = if is_add { t.success } else { t.danger };
        let push_ranges =
            |ranges: &[Range<usize>], spans: &mut Vec<(Range<usize>, HighlightStyle)>| {
                for r in ranges {
                    if !found.iter().any(|f| f.start < r.end && r.start < f.end) {
                        spans.push((
                            r.clone(),
                            HighlightStyle {
                                background_color: Some(color.opacity(0.22)),
                                ..Default::default()
                            },
                        ));
                    }
                }
            };
        {
            let cache = self.inline_cache.borrow();
            if cache.unit == Some(unit)
                && let Some((del_ranges, add_ranges)) = cache.entries.get(&key)
            {
                push_ranges(if is_add { add_ranges } else { del_ranges }, spans);
                return;
            }
        }
        let computed = compute_inline_ranges(del_text, add_text, unit);
        push_ranges(if is_add { &computed.1 } else { &computed.0 }, spans);
        let mut cache = self.inline_cache.borrow_mut();
        if cache.unit != Some(unit) {
            cache.entries.clear();
            cache.unit = Some(unit);
        } else if cache.entries.len() >= MAX_INLINE_CACHE_ENTRIES {
            cache.entries.clear();
        }
        cache.entries.insert(key, computed);
    }
}

fn compute_inline_ranges(del: &str, add: &str, unit: DiffInlineUnit) -> InlineRanges {
    let diff = match unit {
        DiffInlineUnit::Word => similar::TextDiff::from_words(del, add),
        DiffInlineUnit::Character => similar::TextDiff::from_chars(del, add),
    };
    let mut del_ranges = Vec::new();
    let mut add_ranges = Vec::new();
    let mut del_at = 0usize;
    let mut add_at = 0usize;
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            similar::ChangeTag::Equal => {
                del_at += len;
                add_at += len;
            }
            similar::ChangeTag::Delete => {
                let end = del_at + len;
                del_ranges.push(del_at..end);
                del_at = end;
            }
            similar::ChangeTag::Insert => {
                let end = add_at + len;
                add_ranges.push(add_at..end);
                add_at = end;
            }
        }
    }
    (del_ranges, add_ranges)
}

fn highlights(
    row_idx: usize,
    row: &Row,
    peer: Option<(usize, &Row)>,
    state: &DiffState,
    query: &str,
    t: &Theme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let found = find_in(&row.text, query);
    let mut spans = Vec::new();
    if let (Some(peer), Some(unit)) = (peer, state.unit) {
        state.push_inline_highlights((row_idx, row), peer, unit, &found, t, &mut spans);
    }
    spans.extend(found.into_iter().map(|r| {
        (
            r,
            HighlightStyle {
                background_color: Some(t.find_match()),
                ..Default::default()
            },
        )
    }));
    spans.sort_by_key(|(r, _)| r.start);
    spans
}

pub(super) fn cell(
    row_idx: usize,
    row: &Row,
    peer: Option<(usize, &Row)>,
    state: &DiffState,
    query: &str,
    wrap: bool,
    t: &Theme,
) -> AnyElement {
    let color = match row.kind {
        Kind::Add => t.diff_add_bg,
        Kind::Del => t.diff_del_bg,
        Kind::Hunk => t.bg_panel,
        Kind::Ctx => t.bg_editor,
    };
    let old = row.old_no.map_or_else(String::new, |n| n.to_string());
    let new = row.new_no.map_or_else(String::new, |n| n.to_string());
    let numbers = if state.mode == DiffMode::Split {
        if row.kind == Kind::Del { old } else { new }
    } else {
        format!("{old:>4} {new:>4}")
    };
    quilt::h_flex()
        .items_start()
        .min_w_0()
        .flex_1()
        .bg(color)
        .font_family(font_mono())
        .text_size(px(fs_sm()))
        .line_height(relative(1.6))
        .child(
            div()
                .px_2()
                .flex_none()
                .text_color(t.text_muted)
                .child(numbers),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .when(!wrap, gpui::Styled::whitespace_nowrap)
                .child(
                    StyledText::new(row.text.clone())
                        .with_highlights(highlights(row_idx, row, peer, state, query, t)),
                ),
        )
        .into_any_element()
}
