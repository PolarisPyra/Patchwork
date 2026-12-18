//! When an overlay scrollbar shows, and how it fades and widens.
//!
//! A scrollbar shows while the user scrolls, drags its thumb or points at it, and fades away
//! once that has been idle for a while. Adapted from gpui-base 1.0 and gpui-component 1.0
//! (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::time::{Duration, Instant};

use gpui::{App, Global, Pixels};

/// How long a scrollbar stays after the last scroll, drag or hover.
pub const SCROLLBAR_IDLE: Duration = Duration::from_secs(2);
/// How long a scrollbar takes to fade in.
pub const SCROLLBAR_ENTER: Duration = Duration::from_millis(300);
/// How long a scrollbar takes to fade away once its idle hold ends.
pub const SCROLLBAR_EXIT: Duration = Duration::from_millis(500);
/// How long the thumb takes to reach its pointed-at or resting width.
pub const SCROLLBAR_EXPAND: Duration = Duration::from_millis(300);

/// When a scrollbar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarMode {
    /// While the user scrolls, fading away after [`SCROLLBAR_IDLE`].
    #[default]
    Scrolling,
    /// While the pointer is over the scrolled area's bar, or the user scrolls.
    Hover,
    /// Always.
    Always,
}

/// The system's choice, worked out once: reading it can be slow on Windows.
struct SystemScrollbars(ScrollbarMode);

impl Global for SystemScrollbars {}

impl ScrollbarMode {
    /// The mode the platform asks for, as the system draws its own scrollbars.
    ///
    /// Where the system hides its scrollbars, they show while scrolling, or on hover on
    /// Windows. Where it keeps them, Windows always shows them and other systems on hover.
    pub fn system(cx: &mut App) -> Self {
        if let Some(mode) = cx.try_global::<SystemScrollbars>() {
            return mode.0;
        }
        let mode = Self::for_system(
            cx.should_auto_hide_scrollbars(),
            cfg!(target_os = "windows"),
        );
        cx.set_global(SystemScrollbars(mode));
        mode
    }

    /// The mode for a system that does or doesn't `auto_hide` its scrollbars.
    #[must_use]
    pub fn for_system(auto_hide: bool, is_windows: bool) -> Self {
        match (auto_hide, is_windows) {
            (true, true) | (false, false) => Self::Hover,
            (true, false) => Self::Scrolling,
            (false, true) => Self::Always,
        }
    }

    /// Whether a scrollbar in this mode wants to show.
    ///
    /// It does when always shown, while dragged, in hover mode under the pointer, and within
    /// `idle` of the last scroll.
    #[must_use]
    pub fn wants_visible(
        self,
        is_hovered: bool,
        is_dragging: bool,
        last_scroll: Option<Instant>,
        idle: Duration,
        now: Instant,
    ) -> bool {
        self == Self::Always
            || is_dragging
            || (self == Self::Hover && is_hovered)
            || last_scroll.is_some_and(|last| now.saturating_duration_since(last) < idle)
    }

    /// Whether the pointer over the bar keeps it shown: in hover mode, or while it shows anyway.
    #[must_use]
    pub fn hover_keeps_visible(self, is_hovered: bool, is_visible: bool) -> bool {
        is_hovered && (self == Self::Hover || (self == Self::Scrolling && is_visible))
    }

    /// Whether pointing at the thumb counts: in hover mode, or while the bar shows.
    #[must_use]
    pub fn tracks_thumb_hover(self, is_visible: bool) -> bool {
        self == Self::Hover || is_visible
    }
}

/// Starts slow and speeds up, for leaving.
#[must_use]
pub fn ease_in_cubic(t: f32) -> f32 {
    t * t * t
}

/// Starts fast and settles, for arriving.
#[must_use]
pub fn ease_out_cubic(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// A value moving from one target to another over a set time.
#[derive(Debug, Clone, Copy)]
struct Transition<T> {
    from: T,
    target: T,
    started_at: Instant,
    duration: Duration,
}

impl<T: Copy + PartialEq> Transition<T> {
    fn settled(value: T, now: Instant) -> Self {
        Self {
            from: value,
            target: value,
            started_at: now,
            duration: Duration::ZERO,
        }
    }

    /// The value at `now`, and whether it is still moving.
    fn sample(&self, now: Instant, interpolate: impl FnOnce(T, T, f32) -> T) -> (T, bool) {
        if self.from == self.target || self.duration.is_zero() {
            return (self.target, false);
        }
        let linear = now.saturating_duration_since(self.started_at).as_secs_f32()
            / self.duration.as_secs_f32();
        if linear >= 1.0 {
            (self.target, false)
        } else {
            (
                interpolate(self.from, self.target, linear.clamp(0.0, 1.0)),
                true,
            )
        }
    }

    fn start(&mut self, from: T, target: T, duration: Duration, now: Instant) {
        *self = Self {
            from,
            target,
            started_at: now,
            duration,
        };
    }
}

/// The thumb's width, easing toward a new target.
#[derive(Debug, Clone, Copy)]
pub struct WidthAnimation {
    transition: Transition<Pixels>,
    initialized: bool,
}

impl WidthAnimation {
    /// A width not yet set: the first target is taken at once.
    #[must_use]
    pub fn new(now: Instant) -> Self {
        Self {
            transition: Transition::settled(Pixels::ZERO, now),
            initialized: false,
        }
    }

    /// The width at `now`, and whether it is still moving.
    #[must_use]
    pub fn sample(&self, now: Instant) -> (Pixels, bool) {
        self.transition.sample(now, |from, target, t| {
            from + (target - from) * ease_out_cubic(t)
        })
    }

    /// Moves toward `target` over `duration`, then samples `now`.
    ///
    /// A zero duration, as under reduced motion, takes the target at once.
    pub fn set_target(
        &mut self,
        target: Pixels,
        duration: Duration,
        now: Instant,
    ) -> (Pixels, bool) {
        if duration.is_zero() || !self.initialized {
            self.transition.start(target, target, Duration::ZERO, now);
            self.initialized = true;
        } else if self.transition.target != target {
            let from = self.sample(now).0;
            self.transition.start(from, target, duration, now);
        }
        self.sample(now)
    }
}

/// How a scrollbar arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScrollbarEntrance {
    /// It fades in where it is.
    #[default]
    Fade,
    /// It slides in from its edge as it fades in.
    SlideAndFade,
}

impl ScrollbarEntrance {
    /// How a bar in `mode` arrives: it slides in only in hover mode, when the thumb is pointed at.
    #[must_use]
    pub fn for_mode(mode: ScrollbarMode, thumb_hovered: bool) -> Self {
        if mode == ScrollbarMode::Hover && thumb_hovered {
            Self::SlideAndFade
        } else {
            Self::Fade
        }
    }
}

/// What a scrollbar's fade gives at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibilitySample {
    /// How opaque the bar is, from 0 to 1.
    pub opacity: f32,
    /// How far in from its edge the bar is, from 0 (out of sight) to 1 (in place).
    pub position: f32,
    /// Whether it is still moving.
    pub running: bool,
}

/// A scrollbar fading, and sliding, in and out.
///
/// Arriving, the opacity runs on a straight line and the slide eases out; leaving, both ease
/// in, so the bar drifts toward its edge as it fades. A fade that turns back part way takes only
/// the share of its time the distance left needs, so it keeps its speed.
#[derive(Debug, Clone, Copy)]
pub struct Visibility {
    opacity: Transition<f32>,
    position: Transition<f32>,
    entrance: ScrollbarEntrance,
}

impl Visibility {
    /// A scrollbar not showing.
    #[must_use]
    pub fn hidden(now: Instant) -> Self {
        Self {
            opacity: Transition::settled(0.0, now),
            position: Transition::settled(0.0, now),
            entrance: ScrollbarEntrance::Fade,
        }
    }

    /// The fade at `now`.
    #[must_use]
    pub fn sample(&self, now: Instant) -> VisibilitySample {
        let entering =
            self.opacity.target > self.opacity.from || self.position.target > self.position.from;
        let (opacity, opacity_running) = self.opacity.sample(now, |from, target, t| {
            from + (target - from) * if entering { t } else { ease_in_cubic(t) }
        });
        let (position, position_running) = self.position.sample(now, |from, target, t| {
            from + (target - from)
                * if entering {
                    ease_out_cubic(t)
                } else {
                    ease_in_cubic(t)
                }
        });
        VisibilitySample {
            opacity,
            position,
            running: opacity_running || position_running,
        }
    }

    /// Whether any of the scrollbar shows at `now`.
    #[must_use]
    pub fn is_showing(&self, now: Instant) -> bool {
        self.sample(now).opacity > 0.0
    }

    /// Fades toward shown or hidden over `enter` or `exit`; a zero time snaps.
    pub fn set_visible(
        &mut self,
        visible: bool,
        entrance: ScrollbarEntrance,
        enter: Duration,
        exit: Duration,
        now: Instant,
    ) {
        let target = if visible { 1.0 } else { 0.0 };
        let full = if visible { enter } else { exit };
        if full.is_zero() {
            self.opacity.start(target, target, Duration::ZERO, now);
            self.position.start(target, target, Duration::ZERO, now);
            self.entrance = entrance;
            return;
        }
        // Targets are only ever exactly 0 or 1, so this checks which end each channel heads for.
        let heads_for = |end: f32| (end - target).abs() < f32::EPSILON;
        if heads_for(self.opacity.target)
            && heads_for(self.position.target)
            && self.entrance == entrance
        {
            return;
        }
        let sample = self.sample(now);
        let from_position = if visible && entrance == ScrollbarEntrance::Fade {
            1.0
        } else {
            sample.position
        };
        let distance = (target - sample.opacity)
            .abs()
            .max((target - from_position).abs());
        let duration = full.mul_f32(distance);
        self.opacity.start(sample.opacity, target, duration, now);
        self.position.start(from_position, target, duration, now);
        self.entrance = entrance;
    }
}
