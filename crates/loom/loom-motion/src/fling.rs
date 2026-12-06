//! Android's fling physics: how far and how long a flung view coasts, the curve it follows, and
//! settling on a resting place while carrying the finger's speed.

use std::time::Duration;

/// Where the fling curve turns from its start into its landing.
const INFLEXION: f32 = 0.35;
/// `ln(0.78) / ln(0.9)`, Android's fling deceleration rate.
const DECELERATION_RATE: f32 = 2.358_201_8;
/// Earth's gravity in inches a second squared.
const GRAVITY: f32 = 386.087_8;
/// Pixels an inch at density 1, so a dp an inch.
const DENSITY_PPI: f32 = 160.;
/// Android's tuning of gravity for a finger on glass.
const TUNING: f32 = 0.84;
/// Android's scroll friction.
pub const FRICTION: f32 = 0.015;
/// The slowest release, in dp a second, that still flings.
pub const MIN_VELOCITY: f32 = 50.;
/// The fastest release, in dp a second, a fling is taken at.
pub const MAX_VELOCITY: f32 = 8000.;
/// How fast, in dp a second squared, a settle too slow for the fling curve slows down.
const DECELERATION: f32 = 2000.;
/// The fling curve's control points along time and along distance.
const P1: f32 = INFLEXION * START_TENSION;
const P2: f32 = 1. - END_TENSION * (1. - INFLEXION);
const START_TENSION: f32 = 0.5;
const END_TENSION: f32 = 1.;

/// Android's `OverScroller` fling: distances in dp, speeds in dp a second.
///
/// Android works in pixels with gravity scaled by the screen's density; in dp the density
/// cancels out, so the same release coasts the same dp on every screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fling {
    pub friction: f32,
}

impl Default for Fling {
    fn default() -> Self {
        Self { friction: FRICTION }
    }
}

impl Fling {
    /// Friction times gravity in dp a second squared.
    fn coefficient(self) -> f32 {
        self.friction * DENSITY_PPI * GRAVITY * TUNING
    }

    /// The log of the fling's speed against its deceleration, or `None` for no speed.
    fn deceleration(self, velocity: f32) -> Option<f32> {
        let speed = velocity.abs();
        let coefficient = self.coefficient();
        (speed > 0. && coefficient > 0.).then(|| (INFLEXION * speed / coefficient).ln())
    }

    /// How far a fling at `velocity` coasts, signed as `velocity`.
    #[must_use]
    pub fn distance(&self, velocity: f32) -> f32 {
        let Some(l) = self.deceleration(velocity) else {
            return 0.;
        };
        let exponent = DECELERATION_RATE / (DECELERATION_RATE - 1.);
        (self.coefficient() * (exponent * l).exp()).copysign(velocity)
    }

    /// How long a fling at `velocity` coasts.
    #[must_use]
    pub fn duration(&self, velocity: f32) -> Duration {
        let Some(l) = self.deceleration(velocity) else {
            return Duration::ZERO;
        };
        Duration::try_from_secs_f32((l / (DECELERATION_RATE - 1.)).exp()).unwrap_or(Duration::ZERO)
    }

    /// The speed a fling needs to coast `distance`, signed as `distance`.
    #[must_use]
    pub fn velocity_for(&self, distance: f32) -> f32 {
        let coefficient = self.coefficient();
        if distance.abs() <= 0. || coefficient <= 0. {
            return 0.;
        }
        let l = (distance.abs() / coefficient).ln() * (DECELERATION_RATE - 1.) / DECELERATION_RATE;
        (coefficient * l.exp() / INFLEXION).copysign(distance)
    }

    /// Coasts a fling moving at `velocity` on for `dt` seconds: how far it goes, and how fast
    /// it moves after.
    ///
    /// The speed falls so that, at every moment, the distance left is the fling distance of the
    /// speed then. Steps of any length therefore add up to the same Android fling distance.
    #[must_use]
    pub fn coast(&self, velocity: f32, dt: f32) -> (f32, f32) {
        let speed = velocity.abs();
        let coefficient = self.coefficient();
        if speed <= 0. || coefficient <= 0. || dt <= 0. || !speed.is_finite() {
            return (0., velocity);
        }
        let exponent = DECELERATION_RATE / (DECELERATION_RATE - 1.);
        let scale = coefficient * (INFLEXION / coefficient).powf(exponent);
        let left = speed.powf(exponent - 1.) - (exponent - 1.) * dt / (scale * exponent);
        let next = if left > 0. {
            left.powf(1. / (exponent - 1.))
        } else {
            0.
        };
        let moved = scale * (speed.powf(exponent) - next.powf(exponent));
        (moved.copysign(velocity), next.copysign(velocity))
    }

    /// How far a fling at `velocity` has gone after `elapsed`, and how fast it goes then.
    #[must_use]
    pub fn sample(&self, velocity: f32, elapsed: Duration) -> (f32, f32) {
        let distance = self.distance(velocity);
        let length = self.duration(velocity).as_secs_f32();
        if length <= 0. || elapsed.as_secs_f32() >= length {
            return (distance, 0.);
        }
        let (along, slope) = spline(elapsed.as_secs_f32() / length);
        (distance * along, distance / length * slope)
    }
}

/// The fling curve at `progress` through its time, from 0 to 1: the share of the distance
/// covered, and the curve's slope against the average speed.
#[must_use]
pub fn spline(progress: f32) -> (f32, f32) {
    let progress = progress.clamp(0., 1.);
    let (mut low, mut high) = (0_f32, 1_f32);
    let mut x = progress;
    for _ in 0..32 {
        x = f32::midpoint(low, high);
        if curve(P1, P2, x) > progress {
            high = x;
        } else {
            low = x;
        }
    }
    let time_slope = curve_slope(P1, P2, x);
    let slope = if time_slope > f32::EPSILON {
        curve_slope(START_TENSION, END_TENSION, x) / time_slope
    } else {
        0.
    };
    (curve(START_TENSION, END_TENSION, x), slope)
}

/// `3x(1-x)((1-x)a + xb) + x³`, a cubic from 0 to 1 shaped by `a` and `b`.
fn curve(a: f32, b: f32, x: f32) -> f32 {
    3. * x * (1. - x) * ((1. - x) * a + x * b) + x * x * x
}

fn curve_slope(a: f32, b: f32, x: f32) -> f32 {
    let inv = 1. - x;
    3. * a * inv * inv + 6. * (b - a) * x * inv + 3. * (1. - b) * x * x
}

/// How a settle covers its distance.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    /// The fling curve, scaled to land on the distance.
    Spline,
    /// Slowing at a constant rate to a stop on the distance.
    Decelerate,
}

/// A move of a set distance that starts at the speed it was let go with and comes to rest.
///
/// When the release is fast enough the move follows Android's fling curve, starting at exactly
/// the release speed. Otherwise it slows at a constant rate of at least 2000 dp a second squared,
/// starting no slower than the release.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settle {
    distance: f32,
    duration: Duration,
    shape: Shape,
}

impl Settle {
    /// A settle over `distance` let go at `velocity`, both signed the same way.
    #[must_use]
    pub fn new(distance: f32, velocity: f32) -> Self {
        let gap = distance.abs();
        let toward = if distance >= 0. { velocity } else { -velocity };
        if gap <= f32::EPSILON || !gap.is_finite() {
            return Self {
                distance: 0.,
                duration: Duration::ZERO,
                shape: Shape::Decelerate,
            };
        }
        let braking = (2. * gap / DECELERATION).sqrt();
        let toward = if toward.is_finite() {
            toward.min(MAX_VELOCITY)
        } else {
            0.
        };
        let (seconds, shape) = if toward > 0. && gap / (INFLEXION * toward) <= braking {
            (gap / (INFLEXION * toward), Shape::Spline)
        } else {
            let start = toward.max(2. * gap / braking);
            (2. * gap / start, Shape::Decelerate)
        };
        Self {
            distance,
            duration: Duration::try_from_secs_f32(seconds).unwrap_or(Duration::ZERO),
            shape,
        }
    }

    #[must_use]
    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// How far the settle has gone after `elapsed`, and how fast it goes then.
    #[must_use]
    pub fn sample(&self, elapsed: Duration) -> (f32, f32) {
        let length = self.duration.as_secs_f32();
        if length <= 0. || elapsed >= self.duration {
            return (self.distance, 0.);
        }
        let progress = elapsed.as_secs_f32() / length;
        let average = self.distance / length;
        match self.shape {
            Shape::Spline => {
                let (along, slope) = spline(progress);
                (self.distance * along, average * slope)
            }
            Shape::Decelerate => {
                let left = 1. - progress;
                (self.distance * (1. - left * left), 2. * average * left)
            }
        }
    }
}
