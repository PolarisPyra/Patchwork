//! Undo and redo: the text and its selection before each change, with a run of typing kept as one
//! step.

// Rust guideline compliant 2026-10-09

use std::{cell::RefCell, ops::Range, rc::Rc};

use gpui::{Window, base::UndoHistory, prelude::*};

use super::field::{Changed, Redo, TextArea, Undo};

/// How many changes Undo can step back through.
const LIMIT: usize = 200;

/// The text and selection as they were at one point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    content: String,
    selected: Range<usize>,
}

/// One undo step: the state on the other side of the change.
///
/// Undoing or redoing swaps it with the state on screen, so the same step serves both directions.
/// It is shared because the kit's history hands out clones of the steps it keeps.
type Step = Rc<RefCell<Snapshot>>;

/// The changes Undo and Redo step through.
#[derive(Debug)]
pub(crate) struct History {
    steps: UndoHistory<Step>,
    /// Where the last typed character ended, while typing goes on: the next one joins its step.
    pub(crate) typing_at: Option<usize>,
}

impl Default for History {
    fn default() -> Self {
        Self {
            steps: UndoHistory::new().max_undos(LIMIT),
            typing_at: None,
        }
    }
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
            self.steps.push(Rc::new(RefCell::new(now())));
        }
    }

    /// Steps back from `now`, returning the state to show.
    fn undo(&mut self, now: Snapshot) -> Option<Snapshot> {
        let step = self.steps.undo()?;
        Some(Self::swap(&step, now))
    }

    /// Steps forward from `now`, returning the state to show.
    fn redo(&mut self, now: Snapshot) -> Option<Snapshot> {
        let step = self.steps.redo()?;
        Some(Self::swap(&step, now))
    }

    /// Puts `now` into the single step of a transaction and returns what it held. Steps are never
    /// grouped, so every transaction holds exactly one.
    fn swap(transaction: &[Step], now: Snapshot) -> Snapshot {
        let step = transaction
            .first()
            .expect("an undo transaction holds one step");
        std::mem::replace(&mut *step.borrow_mut(), now)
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
        let len = self.content.len();
        self.selected = snapshot.selected.start.min(len)..snapshot.selected.end.min(len);
        self.reversed = false;
        self.marked = None;
        self.history.typing_at = None;
        cx.emit(Changed);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
}
