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

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gpui::{
        AnimationExt as _, Context, IntoElement, Render, Styled as _, TestAppContext, Window, div,
        px,
    };
    use loom_motion::reduced_motion::AnimationScale;

    use super::{Leaving, played, presets, scaled, timed};
    use crate::shared::{animation_scale, set_animation_scale};

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn the_scale_stretches_motion_and_zero_skips_it() {
        let normal = AnimationScale::default();
        let slow = AnimationScale::new(2., 1.);
        let off = AnimationScale::new(0., 1.);
        assert_eq!(timed(normal, MS(300)), Some(MS(300)));
        assert_eq!(timed(slow, MS(300)), Some(MS(600)));
        assert_eq!(timed(off, MS(300)), None);
        assert!((played(normal, MS(300), MS(150)) - 0.5).abs() < 1e-4);
        assert!((played(slow, MS(300), MS(150)) - 0.25).abs() < 1e-4);
        assert!((played(normal, MS(300), MS(900)) - 1.).abs() < f32::EPSILON);
        assert!((played(off, MS(300), Duration::ZERO) - 1.).abs() < f32::EPSILON);
    }

    #[test]
    fn leaving_items_go_once_their_exit_has_played() {
        let start = Instant::now();
        let mut leaving = Leaving::default();
        leaving.push("chip", start);
        leaving.push("later", start + MS(200));
        let normal = AnimationScale::default();
        assert!(leaving.prune(normal, MS(300), start + MS(250)));
        assert_eq!(leaving.iter().count(), 2);
        assert!(leaving.prune(normal, MS(300), start + MS(300)));
        assert_eq!(
            leaving.iter().map(|(item, _)| *item).collect::<Vec<_>>(),
            ["later"]
        );
        assert!(!leaving.prune(AnimationScale::new(1., 0.), MS(300), start));
        assert!(leaving.is_empty());
    }

    struct Probe {
        seen: Rc<Cell<f32>>,
    }

    impl Render for Probe {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
            let seen = Rc::clone(&self.seen);
            div().with_animation(
                "probe",
                scaled(animation_scale(cx), presets::DURATION, presets::STANDARD),
                move |el, delta| {
                    seen.set(delta);
                    el.w(px(delta))
                },
            )
        }
    }

    #[gpui::test]
    fn with_motion_off_the_first_frame_is_the_end_state(cx: &mut TestAppContext) {
        let seen = Rc::new(Cell::new(-1.));
        cx.update(|cx| set_animation_scale(AnimationScale::new(0., 1.), cx));
        let probe = Rc::clone(&seen);
        cx.add_window(move |_, _| Probe { seen: probe });
        cx.run_until_parked();
        assert!((seen.get() - 1.).abs() < f32::EPSILON);
    }

    #[gpui::test]
    fn with_motion_on_the_first_frame_is_the_start_state(cx: &mut TestAppContext) {
        let seen = Rc::new(Cell::new(-1.));
        let probe = Rc::clone(&seen);
        cx.add_window(move |_, _| Probe { seen: probe });
        cx.run_until_parked();
        assert!(seen.get() < 1.);
    }
}
