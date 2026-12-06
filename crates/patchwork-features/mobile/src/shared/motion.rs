//! Timed motion that follows the system's animation scale, and the rows that stay on screen while
//! they animate out.

// Rust guideline compliant 2026-10-09

use std::time::{Duration, Instant};

use gpui::{Animation, AnimationExt as _, App, ElementId, IntoElement, RenderOnce, Window};
pub use loom_motion::animation::Easing;
pub use loom_motion::presets;
use loom_motion::reduced_motion::AnimationScale;

use crate::shared::animation_scale;

/// The length of an animation that has nothing to play: long enough not to divide by zero, so
/// its first frame already shows the end.
const AT_END: Duration = Duration::from_nanos(1);

/// How long an animation of `duration` plays under `scale`, or `None` when motion is off.
#[must_use]
pub fn timed(scale: AnimationScale, duration: Duration) -> Option<Duration> {
    let scaled = scale.duration(duration);
    (!scaled.is_zero()).then_some(scaled)
}

/// An animation of `duration` along `easing`, stretched by `scale`.
///
/// When `scale` turns motion off the animation shows its end state from the first frame.
#[must_use]
pub fn scaled(scale: AnimationScale, duration: Duration, easing: Easing) -> Animation {
    scaled_along(scale, duration, move |x| easing.apply(x))
}

/// An animation of `duration` along the curve `along`, stretched by `scale`.
///
/// When `scale` turns motion off the animation shows its end state from the first frame.
#[must_use]
pub fn scaled_along(
    scale: AnimationScale,
    duration: Duration,
    along: impl Fn(f32) -> f32 + 'static,
) -> Animation {
    match timed(scale, duration) {
        Some(duration) => Animation::new(duration).with_easing(along),
        None => Animation::new(AT_END).with_easing(|_| 1.),
    }
}

/// An animation of `duration` along `easing` under the system's animation scale.
#[must_use]
pub fn motion(duration: Duration, easing: Easing, cx: &App) -> Animation {
    scaled(animation_scale(cx), duration, easing)
}

/// `child` animated by `animator` over `duration` along `easing`, under the system's animation
/// scale, for elements built where the scale can't be read.
#[must_use]
pub fn animated<E: IntoElement + 'static>(
    id: impl Into<ElementId>,
    child: E,
    duration: Duration,
    easing: Easing,
    animator: impl Fn(E, f32) -> E + 'static,
) -> Animated<E> {
    Animated {
        id: id.into(),
        child,
        duration,
        easing,
        animator: Box::new(animator),
    }
}

/// An element that plays one timed animation under the system's animation scale.
#[derive(IntoElement)]
pub struct Animated<E: IntoElement + 'static> {
    id: ElementId,
    child: E,
    duration: Duration,
    easing: Easing,
    animator: Box<dyn Fn(E, f32) -> E>,
}

impl<E: IntoElement + 'static> RenderOnce for Animated<E> {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let animator = self.animator;
        self.child
            .with_animation(self.id, motion(self.duration, self.easing, cx), animator)
    }
}

impl<E: IntoElement + 'static> std::fmt::Debug for Animated<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Animated")
            .field("id", &self.id)
            .field("duration", &self.duration)
            .field("easing", &self.easing)
            .finish_non_exhaustive()
    }
}

/// How far, from 0 to 1 before easing, an animation of `duration` has played after `elapsed`
/// under `scale`: 1 when motion is off.
#[must_use]
pub fn played(scale: AnimationScale, duration: Duration, elapsed: Duration) -> f32 {
    timed(scale, duration).map_or(1., |duration| {
        (elapsed.as_secs_f32() / duration.as_secs_f32()).min(1.)
    })
}

/// Items on their way out, each with the moment it started to leave.
#[derive(Debug, Clone)]
pub struct Leaving<T> {
    items: Vec<(T, Instant)>,
}

impl<T> Default for Leaving<T> {
    fn default() -> Self {
        Self { items: Vec::new() }
    }
}

impl<T> Leaving<T> {
    /// Starts `item` leaving at `now`.
    pub fn push(&mut self, item: T, now: Instant) {
        self.items.push((item, now));
    }

    /// Drops the items whose exit of `duration` under `scale` has finished by `now`, and
    /// tells whether any are still leaving.
    pub fn prune(&mut self, scale: AnimationScale, duration: Duration, now: Instant) -> bool {
        self.items.retain(|(_, since)| {
            played(scale, duration, now.saturating_duration_since(*since)) < 1.
        });
        !self.items.is_empty()
    }

    /// The items still leaving, each with the moment it started.
    pub fn iter(&self) -> impl Iterator<Item = &(T, Instant)> {
        self.items.iter()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Forgets every item at once, as when the screen shows something else.
    pub fn clear(&mut self) {
        self.items.clear();
    }
}
