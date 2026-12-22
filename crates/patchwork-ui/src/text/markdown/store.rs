//! The kit text state behind each Markdown text, kept under the text's key.
//!
//! The view draws a text from its state, and find in chat searches and marks the same state, so
//! what is counted is what is drawn and highlighted.

use std::collections::HashMap;
use std::ops::Range;

use quilt_base::text::{RangeHighlight, RenderedText, TextViewState};
use gpui::{App, AppContext as _, Entity, Global, Hsla, SharedString};
use crate::theme;

use super::file_links;
use super::find::{Found, find_in, highlights};

/// Past this many texts, or this many bytes of their sources, the least recently used are let
/// go, down to [`KEPT_TEXTS`] and [`KEPT_BYTES`]. A text let go is parsed again when it is next
/// drawn or searched.
///
/// A text's state holds its parsed and laid-out form, some forty times its source, so the bytes
/// bound what a long chat measured row by row leaves behind: 64 KiB of source keeps a few
/// megabytes of state, while a screen of text is under a tenth of it, and the texts drawn are
/// the ones used last, so never the ones let go.
const MOST_TEXTS: usize = 512;
const KEPT_TEXTS: usize = 384;
const MOST_BYTES: usize = 64 << 10;
const KEPT_BYTES: usize = 48 << 10;

/// One text's state, with what find last searched and marked in it.
struct Slot {
    state: Entity<TextViewState>,
    used: u64,
    /// The length of the source the state holds.
    bytes: usize,
    has_content: bool,
    /// The needle last searched for, the text it was searched in, and where it was found.
    searched: Option<(String, RenderedText, Vec<Range<usize>>)>,
    /// The matches marked, and the text they were marked on.
    marked: Option<(Found, RenderedText)>,
    /// The text shown all selected, while Ctrl+A has the whole chat selected.
    all: Option<RenderedText>,
}

/// Every Markdown text's state, by key.
#[derive(Default)]
struct Texts {
    slots: HashMap<SharedString, Slot>,
    tick: u64,
    /// The sum of the slots' `bytes`.
    bytes: usize,
    /// The colours the matches were marked in, so a theme change marks them again.
    mark_colors: Option<(Hsla, Hsla)>,
    /// The selection's colour while the whole chat is selected, which every text drawn shows.
    all_selected: Option<Hsla>,
    /// The latest active find highlights by key, re-applied when an evicted slot is recreated.
    active_found: HashMap<SharedString, Found>,
}

/// The longest text whose state parses it as it is made. A longer one is parsed in the
/// background, and needs its state kept to take the result, measured or not.
const PARSED_AT_ONCE: usize = 4 << 10;

impl Global for Texts {}

/// The state of the text `key`, holding `source`, made the first time it is asked for.
pub(super) fn state_for(
    key: &SharedString,
    raw: &str,
    chips: bool,
    cx: &mut App,
) -> Entity<TextViewState> {
    let marked = if chips {
        std::borrow::Cow::Borrowed(raw)
    } else {
        file_links::marked(raw)
    };
    let raw = marked.as_ref();
    let texts = cx.default_global::<Texts>();
    texts.tick += 1;
    let tick = texts.tick;
    let mut grown = 0;
    let existing = texts.slots.get_mut(key).map(|slot| {
        slot.used = tick;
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
    // A row laid out off screen for its height gets a state let go with its elements, as a row
    // out of sight needs none kept.
    if crate::measured_list::measuring(cx) && raw.len() <= PARSED_AT_ONCE {
        return cx.new(|cx| TextViewState::markdown(raw, cx));
    }
    let state = cx.new(|cx| TextViewState::markdown(raw, cx));
    let pending_find = {
        let texts = cx.default_global::<Texts>();
        texts.bytes += raw.len();
        texts.slots.insert(
            key.clone(),
            Slot {
                state: state.clone(),
                used: tick,
                bytes: raw.len(),
                has_content: !raw.trim().is_empty(),
                searched: None,
                marked: None,
                all: None,
            },
        );
        if texts.slots.len() > MOST_TEXTS || texts.bytes > MOST_BYTES {
            let mut ages: Vec<(u64, SharedString)> = texts
                .slots
                .iter()
                .map(|(key, slot)| (slot.used, key.clone()))
                .collect();
            ages.sort_unstable_by_key(|(used, _)| *used);
            // The text just asked for is the newest, and is never let go.
            for (_, old) in ages.iter().take(ages.len() - 1) {
                if texts.slots.len() <= KEPT_TEXTS && texts.bytes <= KEPT_BYTES {
                    break;
                }
                if let Some(slot) = texts.slots.remove(old) {
                    texts.bytes -= slot.bytes;
                }
            }
        }
        texts
            .all_selected
            .is_none()
            .then(|| texts.active_found.get(key).cloned())
            .flatten()
    };
    if let Some(want) = pending_find {
        let t = *theme(cx);
        let rendered = state.read(cx).rendered_text();
        let marked = state.update(cx, |s, cx| {
            s.set_range_highlights(highlights(&want, &t), cx).is_ok()
        });
        if marked && let Some(slot) = cx.default_global::<Texts>().slots.get_mut(key) {
            slot.marked = Some((want, rendered));
        }
    }
    mark_all(key, cx);
    state
}

/// Where `needle` (lowercase) is in the text `key` as it is drawn from `source`, by byte range of
/// its rendered text. `chips` is whether `source` is a user message, drawn with its chips.
///
/// A text over a few kilobytes is parsed in the background the first time, and is found in once
/// that lands.
pub fn found_in(
    key: &SharedString,
    source: &str,
    chips: bool,
    needle: &str,
    cx: &mut App,
) -> Vec<Range<usize>> {
    let state = state_for(key, source, chips, cx);
    let rendered = state.read(cx).rendered_text();
    let Some(slot) = cx.default_global::<Texts>().slots.get_mut(key) else {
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
    ranges
}

/// Whether the text `key` is still being parsed: kept, with a source to show but no text yet.
pub fn is_parsing(key: &SharedString, cx: &App) -> bool {
    cx.try_global::<Texts>()
        .and_then(|texts| texts.slots.get(key))
        .is_some_and(|slot| slot.has_content && slot.state.read(cx).rendered_text().is_empty())
}

/// Release rendered snapshots and match ranges once a search ends.
pub fn clear_search_cache(cx: &mut App) {
    let texts = cx.default_global::<Texts>();
    texts.active_found.clear();
    for slot in texts.slots.values_mut() {
        slot.searched = None;
    }
}

/// Marks `found` in each text by key, and unmarks every other text.
///
/// Only texts whose matches changed are touched, so calling it on every frame costs little.
/// While the whole chat is selected the texts show that instead, and the matches are marked
/// again once it lets go.
pub fn mark_found(found: &HashMap<SharedString, Found>, cx: &mut App) {
    let t = *theme(cx);
    let colors = (t.find_match(), t.find_match_current());
    let texts = cx.default_global::<Texts>();
    texts.active_found = found
        .iter()
        .filter(|(_, f)| !f.ranges.is_empty())
        .map(|(k, f)| (k.clone(), f.clone()))
        .collect();
    if texts.all_selected.is_some() {
        return;
    }
    let recolor = texts.mark_colors.replace(colors) != Some(colors);
    let mut changed = Vec::new();
    for (key, slot) in &mut texts.slots {
        let want = found.get(key).filter(|f| !f.ranges.is_empty());
        let had = slot.marked.as_ref().map(|(f, _)| f);
        // Marks wanted are checked against the text they were put on, which may have changed.
        if recolor || want != had || want.is_some() {
            changed.push((key.clone(), slot.state.clone(), want.cloned()));
        }
    }
    for (key, state, want) in changed {
        let rendered = state.read(cx).rendered_text();
        // Marks already on this same text stay as they are.
        let same = cx
            .default_global::<Texts>()
            .slots
            .get(&key)
            .and_then(|slot| slot.marked.as_ref())
            .is_some_and(|(f, text)| Some(f) == want.as_ref() && *text == rendered);
        if same && !recolor {
            continue;
        }
        let marked = state.update(cx, |s, cx| {
            if let Some(want) = &want {
                s.set_range_highlights(highlights(want, &t), cx).is_ok()
            } else {
                s.clear_range_highlights(cx);
                false
            }
        });
        if let Some(slot) = cx.default_global::<Texts>().slots.get_mut(&key) {
            slot.marked = want.filter(|_| marked).map(|f| (f, rendered));
        }
    }
}

/// Scrolls the line of `range` in the text `key` into view, once the row holding it is laid out.
/// False when no such text is kept.
pub fn reveal(key: &SharedString, range: Range<usize>, cx: &mut App) -> bool {
    let Some(state) = cx
        .default_global::<Texts>()
        .slots
        .get(key)
        .map(|slot| slot.state.clone())
    else {
        return false;
    };
    state.update(cx, |s, cx| s.reveal_range(range, cx).is_ok())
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
    let keys: Vec<SharedString> = texts.slots.keys().cloned().collect();
    for key in &keys {
        mark_all(key, cx);
    }
}

/// Shows the text `key` all selected while the whole chat is, and unmarks it once not. Its text
/// is marked again when it changes, as streamed text grows.
fn mark_all(key: &SharedString, cx: &mut App) {
    let texts = cx.default_global::<Texts>();
    let color = texts.all_selected;
    let Some(slot) = texts.slots.get(key) else {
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
    if let Some(slot) = cx.default_global::<Texts>().slots.get_mut(key) {
        slot.all = all;
        // The find matches the highlight replaced are marked again on the next search.
        slot.marked = None;
    }
}
