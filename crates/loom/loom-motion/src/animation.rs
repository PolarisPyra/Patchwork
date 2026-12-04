use std::time::Duration;

use super::{ease_out, standard};

/// How progress from 0 to 1 is shaped over time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Easing {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
    Standard,
    /// A CSS-style cubic bezier through `(x1, y1)` and `(x2, y2)`.
    CubicBezier(f32, f32, f32, f32),
    /// Material's emphasized curve: a slow start, a steep middle and a long landing, as two
    /// cubic segments joined at `(0.166666, 0.4)`.
    Emphasized,
    /// Android's `OvershootInterpolator` with this tension: past the end, then back to it.
    Overshoot(f32),
}

/// The first segment of the emphasized curve, from `(0, 0)`.
const EMPHASIZED_START: [(f32, f32); 4] =
    [(0., 0.), (0.05, 0.), (0.133_333, 0.06), (0.166_666, 0.4)];
/// The second segment of the emphasized curve, to `(1, 1)`.
const EMPHASIZED_END: [(f32, f32); 4] = [(0.166_666, 0.4), (0.208_333, 0.82), (0.25, 1.), (1., 1.)];

/// A cubic bezier segment's coordinate at `t`, from its four control coordinates.
fn segment(control: [f32; 4], t: f32) -> f32 {
    let [start, first, second, end] = control;
    let inv = 1. - t;
    start * inv * inv * inv
        + 3. * first * t * inv * inv
        + 3. * second * t * t * inv
        + end * t * t * t
}

/// The height of the segment `points` where it crosses `x`, found by bisection.
fn segment_at(points: [(f32, f32); 4], x: f32) -> f32 {
    let [p0, p1, p2, p3] = points;
    let (mut low, mut high) = (0_f32, 1_f32);
    for _ in 0..32 {
        let t = f32::midpoint(low, high);
        if segment([p0.0, p1.0, p2.0, p3.0], t) > x {
            high = t;
        } else {
            low = t;
        }
    }
    segment([p0.1, p1.1, p2.1, p3.1], f32::midpoint(low, high))
}

fn bezier(a: f32, b: f32, t: f32) -> f32 {
    let inv = 1. - t;
    3. * a * t * inv * inv + 3. * b * t * t * inv + t * t * t
}

fn bezier_slope(a: f32, b: f32, t: f32) -> f32 {
    let inv = 1. - t;
    3. * a * inv * inv + 6. * (b - a) * t * inv + 3. * (1. - b) * t * t
}

impl Easing {
    #[must_use]
    pub fn apply(self, x: f32) -> f32 {
        let x = x.clamp(0., 1.);
        match self {
            Self::Linear => x,
            Self::EaseIn => x * x * x,
            Self::EaseOut => ease_out(x),
            Self::EaseInOut => {
                if x < 0.5 {
                    4. * x * x * x
                } else {
                    1. - (-2. * x + 2.).powi(3) / 2.
                }
            }
            Self::Standard => standard(x),
            Self::CubicBezier(x1, y1, x2, y2) => {
                let mut t = x;
                for _ in 0..8 {
                    let slope = bezier_slope(x1, x2, t);
                    if slope.abs() < 1e-6 {
                        break;
                    }
                    t = (t - (bezier(x1, x2, t) - x) / slope).clamp(0., 1.);
                }
                bezier(y1, y2, t)
            }
            Self::Emphasized => {
                if x <= EMPHASIZED_START[3].0 {
                    segment_at(EMPHASIZED_START, x)
                } else {
                    segment_at(EMPHASIZED_END, x)
                }
            }
            Self::Overshoot(tension) => {
                let t = x - 1.;
                t * t * ((tension + 1.) * t + tension) + 1.
            }
        }
    }
}

/// Linear interpolation from `from` to `to`.
#[must_use]
pub fn lerp(from: f32, to: f32, progress: f32) -> f32 {
    from + (to - from) * progress
}

/// A value moving from one number to another over a fixed time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub duration: Duration,
    pub delay: Duration,
    pub easing: Easing,
}

impl Tween {
    #[must_use]
    pub fn new(from: f32, to: f32, duration: Duration, easing: Easing) -> Self {
        Self {
            from,
            to,
            duration,
            delay: Duration::ZERO,
            easing,
        }
    }

    #[must_use]
    pub fn with_delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// How far along the tween is at `elapsed`, from 0 to 1, before easing.
    #[must_use]
    pub fn progress(&self, elapsed: Duration) -> f32 {
        let Some(running) = elapsed.checked_sub(self.delay) else {
            return 0.;
        };
        if self.duration.is_zero() {
            return 1.;
        }
        (running.as_secs_f32() / self.duration.as_secs_f32()).min(1.)
    }

    #[must_use]
    pub fn sample(&self, elapsed: Duration) -> f32 {
        lerp(
            self.from,
            self.to,
            self.easing.apply(self.progress(elapsed)),
        )
    }

    #[must_use]
    pub fn is_finished(&self, elapsed: Duration) -> bool {
        elapsed >= self.delay + self.duration
    }

    /// The same tween played back the other way.
    #[must_use]
    pub fn reversed(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Easing, Tween};

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn every_easing_starts_at_zero_and_lands_on_one() {
        for easing in [
            Easing::Linear,
            Easing::EaseIn,
            Easing::EaseOut,
            Easing::EaseInOut,
            Easing::Standard,
            Easing::CubicBezier(0.42, 0., 0.58, 1.),
            Easing::Emphasized,
            Easing::Overshoot(0.5),
        ] {
            assert!(near(easing.apply(0.), 0.), "{easing:?}");
            assert!(near(easing.apply(1.), 1.), "{easing:?}");
            assert!(easing.apply(0.25) <= easing.apply(0.75), "{easing:?}");
        }
        assert!(near(Easing::CubicBezier(0., 0., 1., 1.).apply(0.3), 0.3));
        assert!(near(Easing::EaseInOut.apply(0.5), 0.5));
    }

    #[test]
    fn tweens_wait_out_their_delay_then_run() {
        let tween = Tween::new(10., 20., Duration::from_millis(100), Easing::Linear)
            .with_delay(Duration::from_millis(50));
        assert!(near(tween.sample(Duration::from_millis(20)), 10.));
        assert!(near(tween.sample(Duration::from_millis(100)), 15.));
        assert!(!tween.is_finished(Duration::from_millis(149)));
        assert!(near(tween.sample(Duration::from_secs(1)), 20.));
        assert!(near(tween.reversed().sample(Duration::from_secs(1)), 10.));
        let instant = Tween::new(0., 1., Duration::ZERO, Easing::Linear);
        assert!(near(instant.sample(Duration::ZERO), 1.));
    }
}
