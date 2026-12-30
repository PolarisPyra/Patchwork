//! Undo and redo: the text and its selection before each change, with a run of typing kept as one
//! step.

use std::{collections::VecDeque, ops::Range};

use gpui::{Window, prelude::*};

use super::field::{Redo, TextArea, Undo};

/// How many changes Undo can step back through.
const LIMIT: usize = 200;

/// How much text the steps back may hold together; past it the oldest go, though the last step
/// always stays. Each step holds the whole text, so a large file keeps fewer.
const MOST_BYTES: usize = 4 << 20;

/// The text and selection as they were at one point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    content: String,
    selected: Range<usize>,
}

/// Snapshots move between stacks without cloning their strings.
#[derive(Debug, Default)]
pub(crate) struct History {
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    /// The text held in `undo`.
    undo_bytes: usize,
    pub(crate) typing_at: Option<usize>,
}

impl History {
    /// Keeps `now`, the state before a change of `range` to `text`, unless the change joins the
    /// typing run in progress or changes nothing.
    ///
    /// `composing` is true while the input method rewrites its marked text: the step began with
    /// it, so those rewrites are not steps of their own.
    fn record(
        &mut self,
        now: impl FnOnce() -> Snapshot,
        range: &Range<usize>,
        text: &str,
        composing: bool,
    ) {
        if (range.is_empty() && text.is_empty()) || composing {
            return;
        }
        let typing =
            range.is_empty() && text.chars().count() == 1 && !text.chars().any(char::is_whitespace);
        let joins = typing && self.typing_at == Some(range.start);
        self.typing_at = typing.then(|| range.start + text.len());
        if !joins {
            self.redo.clear();
            self.push_undo(now());
        }
    }

    /// Keeps `snapshot` as the newest step back, letting the oldest go past `LIMIT` or
    /// `MOST_BYTES`.
    fn push_undo(&mut self, snapshot: Snapshot) {
        self.undo_bytes += snapshot.content.len();
        self.undo.push_back(snapshot);
        while self.undo.len() > 1 && (self.undo.len() > LIMIT || self.undo_bytes > MOST_BYTES) {
            if let Some(old) = self.undo.pop_front() {
                self.undo_bytes -= old.content.len();
            }
        }
    }

    fn undo(&mut self, now: Snapshot) -> Option<Snapshot> {
        let before = self.undo.pop_back()?;
        self.undo_bytes -= before.content.len();
        self.redo.push(now);
        Some(before)
    }

    fn redo(&mut self, now: Snapshot) -> Option<Snapshot> {
        let after = self.redo.pop()?;
        self.push_undo(now);
        Some(after)
    }
}

impl TextArea {
    /// Keeps the text as it is now, before a change of `range` to `text`, so Undo can bring it
    /// back. Characters typed one after another without a break, a space or a line end make one
    /// step.
    pub(crate) fn record(&mut self, range: &Range<usize>, text: &str) {
        let composing = self.marked.is_some();
        let (content, selected) = (&self.content, &self.selected);
        self.history.record(
            || Snapshot {
                content: content.clone(),
                selected: selected.clone(),
            },
            range,
            text,
            composing,
        );
    }

    /// Forgets every change, as when the field is given another text.
    pub(crate) fn forget_history(&mut self) {
        self.history = History::default();
    }

    pub(crate) fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.snapshot();
        if let Some(before) = self.history.undo(now) {
            self.restore(before, window, cx);
        }
    }

    pub(crate) fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.snapshot();
        if let Some(after) = self.history.redo(now) {
            self.restore(after, window, cx);
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            content: self.content.clone(),
            selected: self.selected.clone(),
        }
    }

    /// Puts `snapshot` on screen.
    fn restore(&mut self, snapshot: Snapshot, window: &Window, cx: &mut Context<Self>) {
        self.content = snapshot.content;
        self.bump_content();
        let len = self.content.len();
        self.selected = snapshot.selected.start.min(len)..snapshot.selected.end.min(len);
        self.reversed = false;
        self.marked = None;
        self.history.typing_at = None;
        Self::changed(cx);
        window.notify_text_input_changed(&self.focus);
        self.notify(cx);
    }
}
