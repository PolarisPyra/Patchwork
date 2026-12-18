//! The states a control can be put in: disabled, selected, open, and whether it draws its own
//! focus ring.
//!
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

/// A control that can be turned off: it draws faded and ignores input.
pub trait Disableable {
    /// Turns the control off when `disabled` is true.
    #[must_use]
    fn disabled(self, disabled: bool) -> Self;
}

/// A control that can be picked, such as a tab or a toggled button.
pub trait Selectable: Sized {
    /// Marks the control as picked.
    #[must_use]
    fn selected(self, selected: bool) -> Self;

    /// Whether the control is marked as picked.
    fn is_selected(&self) -> bool;

    /// Marks the trigger of a popover, menu or dropdown while it is open.
    ///
    /// The same as [`selected`](Self::selected) unless the control tells the two apart.
    #[must_use]
    fn open(self, open: bool) -> Self {
        self.selected(open)
    }

    /// Whether the trigger is marked open; [`is_selected`](Self::is_selected) by default.
    fn is_open(&self) -> bool {
        self.is_selected()
    }
}

/// A focusable control that can be told not to draw its focus ring.
pub trait FocusableExt: Sized {
    /// Draws the focus ring when the control has keyboard focus, if `enabled`.
    #[must_use]
    fn focus_ring(self, enabled: bool) -> Self;

    /// Whether the control draws its focus ring.
    fn is_focus_ring_enabled(&self) -> bool;
}
