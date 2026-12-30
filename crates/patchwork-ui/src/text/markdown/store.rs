//! The kit text state behind each Markdown text, kept under the text's key.
//!
//! The view draws a text from its state, and find in chat searches and marks the same state, so
//! what is counted is what is drawn and highlighted.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use lru::LruCache;
use quilt_base::text::{MarkdownExtensions, RangeHighlight, RenderedText, TextViewState};
use gpui::{App, AppContext as _, Entity, Global, Hsla, SharedString};
use crate::theme;

use super::file_links;
use super::find::{Found, find_in, highlights};
use super::plain::searchable_text;

/// Past this many texts, or this many bytes of their sources, the least recently used are let
/// go, down to [`KEPT_TEXTS`] and [`KEPT_BYTES`]. A text let go is parsed again when it is next
/// drawn.
///
/// A text's state holds its parsed and laid-out form, some forty times its source, so the bytes
/// bound what a long chat scrolled row by row leaves behind while keeping a full viewport plus
/// nearby rows resident without thrashing.
const MOST_TEXTS: usize = 512;
const KEPT_TEXTS: usize = 384;
const MOST_BYTES: usize = 256 << 10;
const KEPT_BYTES: usize = 192 << 10;

/// The matches marked in a slot, along with the query and rendered text they were resolved for.
struct Marked {
    needle: String,
    found: Found,
    rendered: RenderedText,
}

/// One text's state, with what find last searched and marked in it.
struct Slot {
    state: Entity<TextViewState>,
    /// The raw source last passed to [`state_for`], to skip link marking and `set_text` on
    /// unchanged frames.
    source: SharedString,
    /// Whether `source` was prepared in `chips` mode (which skips [`file_links::marked`]).
    chips: bool,
    /// The length of the marked source the state holds.
    bytes: usize,
    has_content: bool,
    /// The needle last searched for, the text it was searched in, and where it was found.
    searched: Option<(String, RenderedText, Vec<Range<usize>>)>,
    /// The matches marked, and the query and text they were marked on.
    marked: Option<Marked>,
    /// The text shown all selected, while Ctrl+A has the whole chat selected.
    all: Option<RenderedText>,
}

/// Every Markdown text's state, by key, in least-recently-used order.
struct Texts {
    slots: LruCache<SharedString, Slot>,
    /// The sum of the slots' `bytes`.
    bytes: usize,
    /// The colours the matches were marked in, so a theme change marks them again.
    mark_colors: Option<(Hsla, Hsla)>,
    /// The selection's colour while the whole chat is selected, which every text drawn shows.
    all_selected: Option<Hsla>,
    /// The active find query, used to resolve exact rendered ranges when an off-screen row enters
    /// the cache.
    active_needle: String,
    /// The latest active find highlights by key, re-applied when an evicted or off-screen slot is
    /// created.
    active_found: Arc<HashMap<SharedString, Found>>,
}

impl Default for Texts {
    fn default() -> Self {
        Self {
            slots: LruCache::unbounded(),
            bytes: 0,
            mark_colors: None,
            all_selected: None,
            active_needle: String::new(),
            active_found: Arc::default(),
        }
    }
}

impl Global for Texts {}

/// Reconciles `want` against `rendered` when `needle` is active so off-screen plain-text matches
/// always map to exact byte offsets of `TextViewState`'s rendered text.
fn resolve_found(want: &Found, needle: &str, rendered: &str) -> Found {
    if needle.trim().is_empty() {
        return want.clone();
    }
    let ranges = find_in(rendered, needle);
    let current = want.current.filter(|&i| i < ranges.len());
    Found { ranges, current }
}

fn same_source(a: &SharedString, b: &SharedString) -> bool {
    (a.as_ptr() == b.as_ptr() && a.len() == b.len()) || a.as_ref() == b.as_ref()
}

/// The state of the text `key`, holding `source`, made the first time it is asked for.
pub(super) fn state_for(
    key: &SharedString,
    source: &SharedString,
    chips: bool,
    extensions: &Arc<MarkdownExtensions>,
    cx: &mut App,
) -> Entity<TextViewState> {
    let cached = {
        let texts = cx.default_global::<Texts>();
        let all_selected = texts.all_selected.is_some();
        texts.slots.get_mut(key).and_then(|slot| {
            (slot.chips == chips && same_source(&slot.source, source))
                .then(|| (slot.state.clone(), all_selected || slot.all.is_some()))
        })
    };
    if let Some((state, needs_mark_all)) = cached {
        if needs_mark_all {
            mark_all(key, cx);
        }
        return state;
    }
    let raw = source.as_ref();
    let marked = if chips {
        std::borrow::Cow::Borrowed(raw)
    } else {
        file_links::marked(raw)
    };
    let raw = marked.as_ref();
    let texts = cx.default_global::<Texts>();
    let mut grown = 0;
    let existing = texts.slots.get_mut(key).map(|slot| {
        slot.source = source.clone();
        slot.chips = chips;
        slot.has_content = !raw.trim().is_empty();
        grown = raw.len().saturating_sub(slot.bytes);
        slot.bytes = slot.bytes.max(raw.len());
        slot.state.clone()
    });
    texts.bytes += grown;
    if let Some(state) = existing {
        // TextViewState owns the source and skips unchanged text in set_text.
        state.update(cx, |s, cx| s.set_text(raw, cx));
        mark_all(key, cx);
        return state;
    }
    let extensions = Arc::clone(extensions);
    let state = cx.new(|cx| TextViewState::markdown_with_extensions(raw, extensions, cx));
    let pending_find = {
        let texts = cx.default_global::<Texts>();
        texts.bytes += raw.len();
        if let Some(prev) = texts.slots.put(
            key.clone(),
            Slot {
                state: state.clone(),
                source: source.clone(),
                chips,
                bytes: raw.len(),
                has_content: !raw.trim().is_empty(),
                searched: None,
                marked: None,
                all: None,
            },
        ) {
            texts.bytes = texts.bytes.saturating_sub(prev.bytes);
        }
        if texts.slots.len() > MOST_TEXTS || texts.bytes > MOST_BYTES {
            // The text just asked for is the newest (MRU), and is never let go.
            while texts.slots.len() > 1
                && (texts.slots.len() > KEPT_TEXTS || texts.bytes > KEPT_BYTES)
            {
                let Some((_, slot)) = texts.slots.pop_lru() else {
                    break;
                };
                texts.bytes = texts.bytes.saturating_sub(slot.bytes);
            }
        }
        texts
            .all_selected
            .is_none()
            .then(|| {
                texts
                    .active_found
                    .get(key)
                    .map(|f| (f.clone(), texts.active_needle.clone()))
            })
            .flatten()
    };
    if let Some((want, needle)) = pending_find {
        let t = *theme(cx);
        let rendered = state.read(cx).rendered_text();
        let resolved = resolve_found(&want, &needle, rendered.as_str());
        if !needle.trim().is_empty()
            && let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(key)
        {
            slot.searched = Some((needle.clone(), rendered.clone(), resolved.ranges.clone()));
        }
        if !resolved.ranges.is_empty() {
            let marked = state.update(cx, |s, cx| {
                s.set_range_highlights(highlights(&resolved, &t), cx)
                    .is_ok()
            });
            if marked && let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(key) {
                slot.marked = Some(Marked {
                    needle,
                    found: resolved,
                    rendered,
                });
            }
        }
    }
    mark_all(key, cx);
    state
}

/// Where `needle` (lowercase) is in the text `key` as it is drawn from `source`, by byte range of
/// its rendered text. `chips` is whether `source` is a user message, drawn with its chips.
///
/// If `key` is already cached in `Texts`, searches its live rendered text without disturbing LRU
/// order. Otherwise searches extracted plain text directly so Find in Chat never instantiates
/// `TextViewState` entities for off-screen rows or evicts visible ones.
pub fn found_in(
    key: &SharedString,
    source: &str,
    _chips: bool,
    needle: &str,
    cx: &mut App,
) -> Vec<Range<usize>> {
    let cached_state = cx
        .try_global::<Texts>()
        .and_then(|texts| texts.slots.peek(key).map(|slot| slot.state.clone()));
    if let Some(state) = cached_state {
        let rendered = state.read(cx).rendered_text();
        let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(key) else {
            return find_in(rendered.as_str(), needle);
        };
        if let Some((searched, text, ranges)) = &slot.searched
            && searched == needle
            && *text == rendered
        {
            return ranges.clone();
        }
        let ranges = find_in(rendered.as_str(), needle);
        slot.searched = Some((needle.to_owned(), rendered, ranges.clone()));
        return ranges;
    }
    let plain = searchable_text(source);
    find_in(&plain, needle)
}

/// Whether `key` currently has a live rendered [`TextViewState`] in the cache.
#[must_use]
pub fn is_cached(key: &SharedString, cx: &App) -> bool {
    cx.try_global::<Texts>()
        .is_some_and(|texts| texts.slots.contains(key))
}

/// Whether the text `key` is still being parsed: kept, with a source to show but no text yet.
pub fn is_parsing(key: &SharedString, cx: &App) -> bool {
    cx.try_global::<Texts>()
        .and_then(|texts| texts.slots.peek(key))
        .is_some_and(|slot| slot.has_content && slot.state.read(cx).rendered_text().is_empty())
}

/// Release rendered snapshots and match ranges once a search ends.
pub fn clear_search_cache(cx: &mut App) {
    let texts = cx.default_global::<Texts>();
    texts.active_needle.clear();
    texts.active_found = Arc::default();
    for (_, slot) in &mut texts.slots {
        slot.searched = None;
    }
}

enum MarkAction {
    Clear(SharedString, Entity<TextViewState>),
    Apply(SharedString, Entity<TextViewState>, Found, RenderedText),
    Resolve(SharedString, Entity<TextViewState>, Found, RenderedText),
}

/// Marks `found` in each text by key, and unmarks every other text.
///
/// Only texts whose matches changed are touched, so calling it on every frame costs little.
/// While the whole chat is selected the texts show that instead, and the matches are marked
/// again once it lets go.
pub fn mark_found(needle: &str, found: &Arc<HashMap<SharedString, Found>>, cx: &mut App) {
    let t = *theme(cx);
    let colors = (t.find_match(), t.find_match_current());
    let recolor = {
        let texts = cx.default_global::<Texts>();
        if texts.active_needle != needle {
            texts.active_needle.clear();
            texts.active_needle.push_str(needle);
        }
        if !Arc::ptr_eq(&texts.active_found, found) {
            texts.active_found = Arc::clone(found);
        }
        if texts.all_selected.is_some() {
            return;
        }
        texts.mark_colors.replace(colors) != Some(colors)
    };
    let has_needle = !needle.trim().is_empty();
    let mut actions = Vec::new();
    if let Some(texts) = cx.try_global::<Texts>() {
        for (key, slot) in &texts.slots {
            let Some(want) = found.get(key).filter(|f| !f.ranges.is_empty()) else {
                if slot.marked.is_some() {
                    actions.push(MarkAction::Clear(key.clone(), slot.state.clone()));
                }
                continue;
            };
            let rendered = slot.state.read(cx).rendered_text();
            if has_needle {
                if let Some(marked) = &slot.marked
                    && marked.rendered == rendered
                    && marked.needle == needle
                {
                    let current = want.current.filter(|&i| i < marked.found.ranges.len());
                    if !recolor && current == marked.found.current {
                        continue;
                    }
                    actions.push(MarkAction::Apply(
                        key.clone(),
                        slot.state.clone(),
                        Found {
                            ranges: marked.found.ranges.clone(),
                            current,
                        },
                        rendered,
                    ));
                    continue;
                }
                if let Some((searched_needle, searched_text, ranges)) = &slot.searched
                    && searched_needle == needle
                    && *searched_text == rendered
                {
                    if ranges.is_empty() {
                        if slot.marked.is_some() {
                            actions.push(MarkAction::Clear(key.clone(), slot.state.clone()));
                        }
                    } else {
                        let current = want.current.filter(|&i| i < ranges.len());
                        actions.push(MarkAction::Apply(
                            key.clone(),
                            slot.state.clone(),
                            Found {
                                ranges: ranges.clone(),
                                current,
                            },
                            rendered,
                        ));
                    }
                    continue;
                }
                actions.push(MarkAction::Resolve(
                    key.clone(),
                    slot.state.clone(),
                    want.clone(),
                    rendered,
                ));
            } else {
                let same = slot
                    .marked
                    .as_ref()
                    .is_some_and(|m| m.found == *want && m.rendered == rendered);
                if !same || recolor {
                    actions.push(MarkAction::Apply(
                        key.clone(),
                        slot.state.clone(),
                        want.clone(),
                        rendered,
                    ));
                }
            }
        }
    }
    for action in actions {
        match action {
            MarkAction::Clear(key, state) => {
                state.update(cx, TextViewState::clear_range_highlights);
                if let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(&key) {
                    slot.marked = None;
                }
            }
            MarkAction::Apply(key, state, resolved, rendered) => {
                let marked = state.update(cx, |s, cx| {
                    s.set_range_highlights(highlights(&resolved, &t), cx)
                        .is_ok()
                });
                if let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(&key) {
                    slot.marked = marked.then(|| Marked {
                        needle: needle.to_owned(),
                        found: resolved,
                        rendered,
                    });
                }
            }
            MarkAction::Resolve(key, state, want, rendered) => {
                let resolved = resolve_found(&want, needle, rendered.as_str());
                if let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(&key) {
                    slot.searched =
                        Some((needle.to_owned(), rendered.clone(), resolved.ranges.clone()));
                }
                if resolved.ranges.is_empty() {
                    let had_marked = cx
                        .try_global::<Texts>()
                        .and_then(|texts| texts.slots.peek(&key))
                        .is_some_and(|slot| slot.marked.is_some());
                    if had_marked {
                        state.update(cx, TextViewState::clear_range_highlights);
                        if let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(&key) {
                            slot.marked = None;
                        }
                    }
                    continue;
                }
                let same = cx
                    .try_global::<Texts>()
                    .and_then(|texts| texts.slots.peek(&key))
                    .and_then(|slot| slot.marked.as_ref())
                    .is_some_and(|m| m.found == resolved && m.rendered == rendered);
                if same && !recolor {
                    if let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(&key)
                        && let Some(marked) = &mut slot.marked
                    {
                        marked.needle.clear();
                        marked.needle.push_str(needle);
                    }
                    continue;
                }
                let marked = state.update(cx, |s, cx| {
                    s.set_range_highlights(highlights(&resolved, &t), cx)
                        .is_ok()
                });
                if let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(&key) {
                    slot.marked = marked.then(|| Marked {
                        needle: needle.to_owned(),
                        found: resolved,
                        rendered,
                    });
                }
            }
        }
    }
}

/// Scrolls the line of `range` in the text `key` into view, once the row holding it is laid out.
/// False when no such text is kept.
pub fn reveal(key: &SharedString, range: Range<usize>, cx: &mut App) -> bool {
    let Some((state, exact)) = cx.default_global::<Texts>().slots.peek(key).map(|slot| {
        let exact = slot.marked.as_ref().and_then(|marked| {
            marked
                .found
                .current
                .and_then(|idx| marked.found.ranges.get(idx).cloned())
        });
        (slot.state.clone(), exact)
    }) else {
        return false;
    };
    state.update(cx, |s, cx| {
        s.reveal_range(exact.unwrap_or(range), cx).is_ok()
    })
}

/// Shows every Markdown text as selected, or no longer, as the whole chat is selected by Ctrl+A
/// and let go.
///
/// The texts are only highlighted, not selected: the whole chat copies as one part of the
/// window's selection, and a text selected too would copy twice.
pub(crate) fn show_all_selected(on: bool, cx: &mut App) {
    let color = on.then(|| theme(cx).text_selection());
    let texts = cx.default_global::<Texts>();
    if texts.all_selected == color {
        return;
    }
    texts.all_selected = color;
    let keys: Vec<SharedString> = texts.slots.iter().map(|(k, _)| k.clone()).collect();
    for key in &keys {
        mark_all(key, cx);
    }
}

/// Shows the text `key` all selected while the whole chat is, and unmarks it once not. Its text
/// is marked again when it changes, as streamed text grows.
fn mark_all(key: &SharedString, cx: &mut App) {
    let texts = cx.default_global::<Texts>();
    let color = texts.all_selected;
    let Some(slot) = texts.slots.peek(key) else {
        return;
    };
    let state = slot.state.clone();
    let shown = slot.all.clone();
    let all = match color {
        Some(color) => {
            let rendered = state.read(cx).rendered_text();
            if shown.as_ref() == Some(&rendered) {
                return;
            }
            let whole = RangeHighlight::new(0..rendered.len(), color);
            let marked = state.update(cx, |s, cx| s.set_range_highlights([whole], cx).is_ok());
            marked.then_some(rendered)
        }
        None if shown.is_some() => {
            state.update(cx, TextViewState::clear_range_highlights);
            None
        }
        None => return,
    };
    if let Some(slot) = cx.default_global::<Texts>().slots.peek_mut(key) {
        slot.all = all;
        // The find matches the highlight replaced are marked again on the next search.
        slot.marked = None;
    }
}
