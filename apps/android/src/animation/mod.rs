//! The app's moves between places: the menu sliding in and out, and a page sliding off as the
//! app goes back. They only animate; the gestures that drive them live in [`crate::gesture`].

// Rust guideline compliant 2026-10-09

pub(crate) mod drawer;
pub(crate) mod page;

/// A cubic ease-out over `x` from 0 to 1: fast at first, gentle as it lands.
fn ease_out(x: f32) -> f32 {
    1. - (1. - x.clamp(0., 1.)).powi(3)
}
