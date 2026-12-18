//! Scrolling: Quilt's overlay scrollbar and the scroll areas that carry it.

// Rust guideline compliant 2026-10-09

mod reveal;
mod scrollable;
mod scrollbar;
mod state;

pub use scrollable::{Scrollable, ScrollableElement};
pub use scrollbar::Scrollbar;
