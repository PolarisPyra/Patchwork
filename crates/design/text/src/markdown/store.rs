//! The kit text state behind each Markdown text, kept under the text's key.
//!
//! The view draws a text from its state, and find in chat searches and marks the same state, so
//! what is counted is what is drawn and highlighted.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::ops::Range;

use gpui::base::text::{RenderedText, TextViewState};
use gpui::{App, AppContext as _, Entity, Global, Hsla, SharedString};
use patchwork_design_theme::theme;

use super::chips::with_chips;
use super::find::{Found, find_in, highlights};

/// Past this many texts the least recently used are let go, down to [`KEPT_TEXTS`]. A text let go
/// is parsed again when it is next drawn or searched.
const MOST_TEXTS: usize = 4096;
const KEPT_TEXTS: usize = 3072;

/// One text's state, with what find last searched and marked in it.
struct Slot {
    state: Entity<TextViewState>,
    used: u64,
    /// The needle last searched for, the text it was searched in, and where it was found.
    searched: Option<(String, RenderedText, Vec<Range<usize>>)>,
    /// The matches marked, and the text they were marked on.
    marked: Option<(Found, RenderedText)>,
}

/// Every Markdown text's state, by key.
#[derive(Default)]
struct Texts {
    slots: HashMap<SharedString, Slot>,
    tick: u64,
    /// The colours the matches were marked in, so a theme change marks them again.
    mark_colors: Option<(Hsla, Hsla)>,
}

impl Global for Texts {}

/// The source a text's state holds: a user message's with its chips in the inline-code style.
fn source_of(source: &str, chips: bool) -> String {
    if chips {
        with_chips(source)
    } else {
        source.to_owned()
    }
}

/// The state of the text `key`, holding `source`, made the first time it is asked for.
pub(super) fn state_for(
    key: &SharedString,
    source: &str,
    chips: bool,
    cx: &mut App,
) -> Entity<TextViewState> {
    let source = source_of(source, chips);
    let texts = cx.default_global::<Texts>();
    texts.tick += 1;
    let tick = texts.tick;
    let existing = texts.slots.get_mut(key).map(|slot| {
        slot.used = tick;
        slot.state.clone()
    });
    if let Some(state) = existing {
        // A no-op while the text is unchanged; streamed text is appended.
        state.update(cx, |s, cx| s.set_text(&source, cx));
        return state;
    }
    let state = cx.new(|cx| TextViewState::markdown(&source, cx));
    let texts = cx.default_global::<Texts>();
    texts.slots.insert(
        key.clone(),
        Slot {
            state: state.clone(),
            used: tick,
            searched: None,
            marked: None,
        },
    );
    if texts.slots.len() > MOST_TEXTS {
        let mut ages: Vec<(u64, SharedString)> = texts
            .slots
            .iter()
            .map(|(key, slot)| (slot.used, key.clone()))
            .collect();
        ages.sort_unstable_by_key(|(used, _)| *used);
        let drop = texts.slots.len() - KEPT_TEXTS;
        for (_, key) in ages.into_iter().take(drop) {
            texts.slots.remove(&key);
        }
    }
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

/// Marks `found` in each text by key, and unmarks every other text.
///
/// Only texts whose matches changed are touched, so calling it on every frame costs little.
pub fn mark_found(found: &HashMap<SharedString, Found>, cx: &mut App) {
    let t = *theme(cx);
    let colors = (t.find_match(), t.find_match_current());
    let texts = cx.default_global::<Texts>();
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

/// Selects all of every Markdown text kept, as Ctrl+A over the chat shows it.
pub fn select_all_texts(cx: &mut App) {
    let states: Vec<_> = cx
        .default_global::<Texts>()
        .slots
        .values()
        .map(|slot| slot.state.clone())
        .collect();
    for state in states {
        state.update(cx, TextViewState::select_all);
    }
}
