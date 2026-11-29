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

#[cfg(test)]
mod tests {
    use std::ops::Range;

    use super::{History, LIMIT, Snapshot};

    fn state(content: &str, caret: usize) -> Snapshot {
        Snapshot {
            content: content.to_owned(),
            selected: caret..caret,
        }
    }

    /// Records the change of `range` in `now` to `text` and returns the state after it.
    fn edit(history: &mut History, now: &Snapshot, range: Range<usize>, text: &str) -> Snapshot {
        history.record(|| now.clone(), &range, text, false);
        let mut content = now.content.clone();
        content.replace_range(range.clone(), text);
        state(&content, range.start + text.len())
    }

    #[test]
    fn a_typing_run_undoes_as_one_step() {
        let mut history = History::default();
        let empty = state("", 0);
        let a = edit(&mut history, &empty, 0..0, "a");
        let ab = edit(&mut history, &a, 1..1, "b");
        let abc = edit(&mut history, &ab, 2..2, "c");

        assert_eq!(history.undo(abc.clone()), Some(empty.clone()));
        assert_eq!(history.undo(empty.clone()), None);
        assert_eq!(history.redo(empty), Some(abc));
    }

    #[test]
    fn a_space_ends_the_typing_run() {
        let mut history = History::default();
        let empty = state("", 0);
        let a = edit(&mut history, &empty, 0..0, "a");
        let a_space = edit(&mut history, &a, 1..1, " ");
        let a_space_b = edit(&mut history, &a_space, 2..2, "b");

        assert_eq!(history.undo(a_space_b), Some(a_space.clone()));
        assert_eq!(history.undo(a_space), Some(a));
    }

    #[test]
    fn typing_elsewhere_starts_a_new_step() {
        let mut history = History::default();
        let start = state("xy", 0);
        let ax = edit(&mut history, &start, 0..0, "a");
        let after_y = edit(&mut history, &ax, 3..3, "b");

        assert_eq!(history.undo(after_y), Some(ax.clone()));
        assert_eq!(history.undo(ax), Some(start));
    }

    #[test]
    fn a_new_change_clears_redo() {
        let mut history = History::default();
        let empty = state("", 0);
        let pasted = edit(&mut history, &empty, 0..0, "hello");
        let undone = history.undo(pasted).expect("one step to undo");
        let _ = edit(&mut history, &undone, 0..0, "bye");

        assert_eq!(history.redo(undone), None);
    }

    #[test]
    fn undo_and_redo_alternate_through_the_same_step() {
        let mut history = History::default();
        let empty = state("", 0);
        let pasted = edit(&mut history, &empty, 0..0, "hello");

        for _ in 0..3 {
            assert_eq!(history.undo(pasted.clone()), Some(empty.clone()));
            assert_eq!(history.redo(empty.clone()), Some(pasted.clone()));
        }
    }

    #[test]
    fn composing_and_empty_changes_are_not_steps() {
        let mut history = History::default();
        let now = state("abc", 3);
        history.record(|| now.clone(), &(3..3), "", false);
        history.record(|| now.clone(), &(0..3), "x", true);

        assert_eq!(history.undo(now), None);
    }

    #[test]
    fn the_oldest_steps_fall_off_past_the_limit() {
        let mut history = History::default();
        let mut now = state("", 0);
        for _ in 0..=LIMIT {
            let end = now.content.len();
            now = edit(&mut history, &now, end..end, "ab");
        }
        let mut undos = 0;
        while let Some(before) = history.undo(now.clone()) {
            now = before;
            undos += 1;
        }

        assert_eq!(undos, LIMIT);
        assert_eq!(now.content, "ab");
    }
}
