//! The text field as a form field: built as a one-line input or a box of lines, read and set as
//! a value, and reporting its edits and Enter presses as [`InputEvent`]s.

// Rust guideline compliant 2026-10-09

use gpui::{EventEmitter, SharedString, Window, prelude::*};

use super::field::{Changed, TextArea};

/// What a form field reports: its text changed, or Enter was pressed in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// The text changed, by typing, pasting, undoing or a button; not by [`TextArea::set_value`].
    Change,
    /// Enter was pressed: `secondary` with Ctrl, `shift` with Shift.
    PressEnter { secondary: bool, shift: bool },
}

impl EventEmitter<InputEvent> for TextArea {}

impl TextArea {
    /// A one-line form field: Enter is reported and passed on, and Up and Down go to its owner.
    pub fn input(cx: &mut Context<Self>) -> Self {
        let mut area = Self::new("", "", cx);
        area.single_line = true;
        area.form = true;
        area
    }

    /// A form field with lines: Enter starts a new line, as Shift+Enter does, and Ctrl+Enter is
    /// reported and passed on. It shows one row until [`auto_grow`](Self::auto_grow) says more.
    pub fn multi_line(cx: &mut Context<Self>) -> Self {
        let mut area = Self::new("", "", cx);
        area.enter_newline = true;
        area.form = true;
        area
    }

    /// Shows `placeholder` while the field is empty.
    #[must_use]
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Draws the text as dots, as a secret is, and keeps it off the clipboard.
    #[must_use]
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// Starts the field with `value`, which Undo does not take back.
    #[must_use]
    pub fn default_value(mut self, value: impl Into<SharedString>) -> Self {
        let value = value.into();
        self.content = value.to_string();
        self.place_caret_for_value();
        self
    }

    /// Grows a field with lines from `min` rows to `max` as its text does; past `max` it scrolls.
    #[must_use]
    pub fn auto_grow(mut self, min: usize, max: usize) -> Self {
        self.rows = (min.max(1), max.max(min).max(1));
        self
    }

    /// Makes Enter report and pass on, as a one-line field does, and Shift+Enter start a line.
    #[must_use]
    pub fn submit_on_enter(mut self, submit: bool) -> Self {
        self.enter_newline = !submit;
        self
    }

    /// The rows a field with lines shows at the least and at the most.
    #[must_use]
    pub fn rows(&self) -> (usize, usize) {
        self.rows
    }

    /// The text.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.content
    }

    /// Replaces the text without reporting a change, and forgets what Undo could take back. A
    /// one-line field puts the caret at the end, a field with lines at the start.
    pub fn set_value(
        &mut self,
        value: impl Into<SharedString>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.into();
        self.set_text(&value, cx);
        self.place_caret_for_value();
    }

    /// Changes the placeholder.
    pub fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    /// Draws the text as dots, or as typed.
    pub fn set_masked(&mut self, masked: bool, _: &mut Window, cx: &mut Context<Self>) {
        self.masked = masked;
        cx.notify();
    }

    /// Gives the field the keyboard focus.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    /// Reports that the text changed, both as [`Changed`] and as [`InputEvent::Change`].
    pub(crate) fn changed(cx: &mut Context<Self>) {
        cx.emit(Changed);
        cx.emit(InputEvent::Change);
    }

    /// Reports Enter as an [`InputEvent`], in a form field only.
    pub(crate) fn pressed_enter(&self, secondary: bool, shift: bool, cx: &mut Context<Self>) {
        if self.form {
            cx.emit(InputEvent::PressEnter { secondary, shift });
        }
    }

    fn place_caret_for_value(&mut self) {
        let at = if self.single_line {
            self.content.len()
        } else {
            0
        };
        self.selected = at..at;
        self.reversed = false;
        self.marked = None;
    }
}
