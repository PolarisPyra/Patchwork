//! Android's named motion presets: timing curves, their default length, and the default spring.

use std::time::Duration;

use crate::animation::Easing;
use crate::spring::Spring;

/// The default length of a timed animation.
pub const DURATION: Duration = Duration::from_millis(300);
/// The default curve: `(0.2, 0, 0, 1)`.
pub const STANDARD: Easing = Easing::CubicBezier(0.2, 0., 0., 1.);
/// Entering at speed and slowing down: `(0, 0, 0.2, 1)`.
pub const DECELERATED: Easing = Easing::CubicBezier(0., 0., 0.2, 1.);
/// Android's fast-out-slow-in interpolator: `(0.4, 0, 0.2, 1)`.
pub const FAST_OUT_SLOW_IN: Easing = Easing::CubicBezier(0.4, 0., 0.2, 1.);
/// Material's emphasized two-segment curve.
pub const EMPHASIZED: Easing = Easing::Emphasized;
/// Android's `OvershootInterpolator(0.5)`.
pub const OVERSHOOT: Easing = Easing::Overshoot(0.5);
/// The curve the software keyboard slides with: `(0, 0, 0.2, 1)`.
pub const KEYBOARD: Easing = Easing::CubicBezier(0., 0., 0.2, 1.);
/// The default spring: mass 1, stiffness 100, damping 10, a damping ratio of 0.5.
pub const SPRING: Spring = Spring {
    stiffness: 100.,
    damping: 10.,
    mass: 1.,
};

#[cfg(test)]
mod tests {
    use super::{DECELERATED, EMPHASIZED, FAST_OUT_SLOW_IN, KEYBOARD, OVERSHOOT, SPRING, STANDARD};

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 2e-3
    }

    #[test]
    fn the_curves_pass_through_androids_values() {
        assert!(
            near(STANDARD.apply(0.5), 0.877_8),
            "{}",
            STANDARD.apply(0.5)
        );
        assert!(
            near(DECELERATED.apply(0.5), 0.839_2),
            "{}",
            DECELERATED.apply(0.5)
        );
        assert!(near(FAST_OUT_SLOW_IN.apply(0.5), 0.775_6));
        assert_eq!(KEYBOARD, DECELERATED);
        assert!(
            near(EMPHASIZED.apply(0.1), 0.093_5),
            "{}",
            EMPHASIZED.apply(0.1)
        );
        assert!(near(EMPHASIZED.apply(0.166_666), 0.4));
        assert!(
            near(EMPHASIZED.apply(0.5), 0.950_6),
            "{}",
            EMPHASIZED.apply(0.5)
        );
        assert!(near(OVERSHOOT.apply(0.5), 0.937_5));
        assert!(OVERSHOOT.apply(0.8) > 1.);
        assert!(near(OVERSHOOT.apply(1.), 1.));
    }

    #[test]
    fn the_default_spring_is_half_damped() {
        assert!((SPRING.damping_ratio() - 0.5).abs() < 1e-6);
    }
}
