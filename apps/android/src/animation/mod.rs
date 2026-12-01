//! The app's moves between places: the menu sliding in and out, and a page sliding off as the
//! app goes back. They only animate; the gestures that drive them live in [`crate::gesture`].

// Rust guideline compliant 2026-10-09

pub(crate) mod drawer;
pub(crate) mod page;

/// A cubic ease-out over `x` from 0 to 1: fast at first, gentle as it lands.
fn ease_out(x: f32) -> f32 {
    1. - (1. - x.clamp(0., 1.)).powi(3)
}

/// Cubic bezier `(0.2, 0.0, 0.0, 1.0)` matching Claude Android's fast-out-slow-in page transition.
fn fast_out_slow_in(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    if x <= 0. || x >= 1. {
        return x;
    }
    let mut t = x;
    for _ in 0..5 {
        let inv = 1. - t;
        let bx = 0.6 * t * inv * inv + t * t * t;
        let dx = 0.6 * (1. - 4. * t + 3. * t * t) + 3. * t * t;
        t = (t - (bx - x) / dx).clamp(0., 1.);
    }
    t * t * (3. - 2. * t)
}
