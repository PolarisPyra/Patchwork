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
