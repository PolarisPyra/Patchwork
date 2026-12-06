//! The app's buttons: gpui-kit's, with the pointing-hand cursor.

// Rust guideline compliant 2026-11-29

use gpui::ElementId;
use gpui::component::button::Button;
use gpui::prelude::*;

/// A gpui-kit button that shows the pointing-hand cursor on hover. gpui-kit gives its buttons the
/// arrow, so the app builds every desktop button here instead of with [`Button::new`].
pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

/// The narrowest an [`action_button`] gets, so a row's OK and Cancel come out one size.
pub const ACTION_MIN_W: f32 = 88.;

/// A labelled button that does something in a dialog, a form or a settings row: the kit's
/// medium button, 32px tall with 14px text, so its label reads at a glance.
///
/// Icon-only buttons and the buttons in dense strips (tabs, toolbars, hunk headers) keep the
/// kit's smaller sizes.
pub fn action_button(id: impl Into<ElementId>) -> Button {
    // The kit's default size is medium.
    button(id).min_w(gpui::px(ACTION_MIN_W))
}
