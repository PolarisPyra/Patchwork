//! Layout shorthands for any styled element: a row, a column, and replaying a saved style.
//!
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{Div, FontWeight, Refineable as _, StyleRefinement, Styled, div};

/// A row that centers its children on the cross axis.
#[must_use]
#[track_caller]
pub fn h_flex() -> Div {
    div().h_flex()
}

/// A column whose children stretch across the cross axis.
#[must_use]
#[track_caller]
pub fn v_flex() -> Div {
    div().v_flex()
}

/// Shorthands on top of GPUI's [`Styled`].
pub trait StyledExt: Styled + Sized {
    /// Lays the style in `style` over this element's own.
    #[must_use]
    fn refine_style(mut self, style: &StyleRefinement) -> Self {
        self.style().refine(style);
        self
    }

    /// Lays children out in a row, centered on the cross axis.
    ///
    /// Not the mirror of [`v_flex`](Self::v_flex): a column inside the row takes its content's
    /// height, not the row's, unless it is given `h_full()`.
    #[must_use]
    fn h_flex(self) -> Self {
        self.flex().flex_row().items_center()
    }

    /// Lays children out in a column, stretching them across the cross axis.
    #[must_use]
    fn v_flex(self) -> Self {
        self.flex().flex_col()
    }

    /// Medium weight text.
    #[must_use]
    fn font_medium(self) -> Self {
        self.font_weight(FontWeight::MEDIUM)
    }
}

impl<E: Styled> StyledExt for E {}
