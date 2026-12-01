//! The app's one swipe: sideways on a first screen, which draws the menu out and pushes it back.
//! Gestures only read fingers; the moves they set off live in [`crate::animation`].

// Rust guideline compliant 2026-10-09

pub(crate) mod drawer_swipe;
