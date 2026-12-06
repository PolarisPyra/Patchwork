use std::time::Duration;

use crate::animation::Tween;

/// What the user asked of motion in their system settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MotionPreference {
    #[default]
    Full,
    Reduced,
}

/// How an animation should play under the user's preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionPolicy {
    Animate,
    /// A short fade stands in for movement.
    Crossfade(Duration),
    Instant,
}

const CROSSFADE: Duration = Duration::from_millis(150);

/// The system's animation speed settings, Android's animator duration scale and transition
/// animation scale. 1 is normal speed, 2 twice as slow, 0 off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimationScale {
    animator: f32,
    transition: f32,
}

impl Default for AnimationScale {
    fn default() -> Self {
        Self {
            animator: 1.,
            transition: 1.,
        }
    }
}

impl AnimationScale {
    /// The scales as the system reports them; one that is not a number reads as normal speed and
    /// a negative one as off.
    #[must_use]
    pub fn new(animator: f32, transition: f32) -> Self {
        let sane = |scale: f32| if scale.is_finite() { scale.max(0.) } else { 1. };
        Self {
            animator: sane(animator),
            transition: sane(transition),
        }
    }

    #[must_use]
    pub fn animator(&self) -> f32 {
        self.animator
    }

    #[must_use]
    pub fn transition(&self) -> f32 {
        self.transition
    }

    /// Whether either scale turns animation off, so motion should jump to its end.
    #[must_use]
    pub fn is_off(&self) -> bool {
        self.animator <= 0. || self.transition <= 0.
    }

    /// What the scales ask of motion: reduced when either turns animation off.
    #[must_use]
    pub fn preference(&self) -> MotionPreference {
        if self.is_off() {
            MotionPreference::Reduced
        } else {
            MotionPreference::Full
        }
    }

    /// How long an animation of `duration` plays: stretched by the animator scale, as Android's
    /// own animators are, and nothing when animation is off.
    #[must_use]
    pub fn duration(&self, duration: Duration) -> Duration {
        if self.is_off() {
            Duration::ZERO
        } else {
            Duration::try_from_secs_f64(duration.as_secs_f64() * f64::from(self.animator))
                .unwrap_or(duration)
        }
    }

    /// `tween` with its delay and duration scaled.
    #[must_use]
    pub fn tween(&self, tween: Tween) -> Tween {
        Tween {
            duration: self.duration(tween.duration),
            delay: self.duration(tween.delay),
            ..tween
        }
    }
}

impl MotionPreference {
    /// How to play a movement: a large one turns into a crossfade, a small one is dropped.
    #[must_use]
    pub fn policy(self, moves_content: bool) -> MotionPolicy {
        match (self, moves_content) {
            (Self::Full, _) => MotionPolicy::Animate,
            (Self::Reduced, true) => MotionPolicy::Crossfade(CROSSFADE),
            (Self::Reduced, false) => MotionPolicy::Instant,
        }
    }

    /// `tween` as the preference allows: unchanged, or ending at once.
    #[must_use]
    pub fn adapt(self, tween: Tween) -> Tween {
        match self {
            Self::Full => tween,
            Self::Reduced => Tween {
                duration: Duration::ZERO,
                delay: Duration::ZERO,
                ..tween
            },
        }
    }
}
