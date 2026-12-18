//! A slider: its state and value, the events it sends, and the math that maps a pointer to a
//! value and steps a value from the keys.
//!
//! Two layers draw it. [`Slider`] is the finished control, with its bar, fill and thumbs.
//! [`base`] holds the unstyled parts it is built from, for a caller that draws its own: a
//! root that takes focus, keys and accessibility actions, a track that takes clicks and drags,
//! an indicator whose bounds map the pointer to a value, and a draggable thumb.
//!
//! Adapted from gpui-base 1.0 and gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

mod parts;
mod view;

use std::ops::Range;

use gpui::{
    Along as _, Axis, Bounds, Context, EventEmitter, Keystroke, Pixels, Point, Window,
    accesskit::ActionData, px,
};

pub use view::Slider;

/// The unstyled parts a slider is built from, under the names gpui-base gave them.
pub mod base {
    pub use super::parts::{Slider, SliderIndicator, SliderThumb, SliderTrack};
    pub use super::{SliderEvent, SliderState, SliderValue};
}

/// Events emitted by the [`SliderState`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SliderEvent {
    /// Emitted continuously while the slider value is being changed by the user.
    Change(SliderValue),
    /// Emitted once when the user releases the slider after a drag or click, and after
    /// each step from the keyboard or an assistive technology.
    Release(SliderValue),
}

/// The value of a slider: one value, or a range between two thumbs.
///
/// An `f32` converts to a single value, and an `(f32, f32)` tuple or a `Range<f32>` to a
/// range. The default is `SliderValue::Single(0.0)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderValue {
    /// One thumb at this value.
    Single(f32),
    /// Two thumbs, at the start and at the end.
    Range(f32, f32),
}

impl std::fmt::Display for SliderValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Single(value) => write!(f, "{value}"),
            Self::Range(start, end) => write!(f, "{start}..{end}"),
        }
    }
}

impl From<f32> for SliderValue {
    fn from(value: f32) -> Self {
        Self::Single(value)
    }
}

impl From<(f32, f32)> for SliderValue {
    fn from(value: (f32, f32)) -> Self {
        Self::Range(value.0, value.1)
    }
}

impl From<Range<f32>> for SliderValue {
    fn from(value: Range<f32>) -> Self {
        Self::Range(value.start, value.end)
    }
}

impl Default for SliderValue {
    fn default() -> Self {
        Self::Single(0.)
    }
}

impl SliderValue {
    /// The value with each end clamped to `min..=max`.
    #[must_use]
    pub fn clamp(self, min: f32, max: f32) -> Self {
        match self {
            Self::Single(value) => Self::Single(value.clamp(min, max)),
            Self::Range(start, end) => Self::Range(start.clamp(min, max), end.clamp(min, max)),
        }
    }

    /// Whether this is a single value.
    #[must_use]
    pub fn is_single(&self) -> bool {
        matches!(self, Self::Single(_))
    }

    /// Whether this is a range of values.
    #[must_use]
    pub fn is_range(&self) -> bool {
        matches!(self, Self::Range(_, _))
    }

    /// The start of a range, or the single value.
    #[must_use]
    pub fn start(&self) -> f32 {
        match self {
            Self::Single(value) | Self::Range(value, _) => *value,
        }
    }

    /// The end of a range, or the single value.
    #[must_use]
    pub fn end(&self) -> f32 {
        match self {
            Self::Single(value) | Self::Range(_, value) => *value,
        }
    }

    fn set_start(&mut self, value: f32) {
        if let Self::Range(_, end) = self {
            *self = Self::Range(value.min(*end), *end);
        } else {
            *self = Self::Single(value);
        }
    }

    fn set_end(&mut self, value: f32) {
        if let Self::Range(start, _) = self {
            *self = Self::Range(*start, value.max(*start));
        } else {
            *self = Self::Single(value);
        }
    }
}

/// The state of a slider, shared by its parts: range, step, value, and where it was drawn.
#[derive(Debug)]
pub struct SliderState {
    min: f32,
    max: f32,
    step: f32,
    value: SliderValue,
    /// Where the thumbs stand, from 0 to 1. A single value uses only `end`; `start` is 0.
    percentage: Range<f32>,
    /// The indicator's bounds when last drawn, which map a pointer to a value.
    bounds: Bounds<Pixels>,
    /// Whether a press or drag is under way, so [`SliderEvent::Release`] follows only one.
    dragging: bool,
    /// The touch drag this slider claimed, while one is live.
    touch_drag: Option<TouchDrag>,
}

/// A touch drag claimed by a slider.
#[derive(Debug, Clone, Copy)]
struct TouchDrag {
    /// Identifies the gesture: every event of one drag carries the same start.
    start_position: Point<Pixels>,
    /// Whether it moves the range start thumb.
    is_start: bool,
}

impl Default for SliderState {
    fn default() -> Self {
        Self::new()
    }
}

impl SliderState {
    /// A slider from 0 to 100 in steps of 1, at 0.
    #[must_use]
    pub fn new() -> Self {
        Self {
            min: 0.,
            max: 100.,
            step: 1.,
            value: SliderValue::default(),
            percentage: 0.0..0.0,
            bounds: Bounds::default(),
            dragging: false,
            touch_drag: None,
        }
    }

    /// Sets the minimum value, default 0.
    #[must_use]
    pub fn min(mut self, min: f32) -> Self {
        self.min = min;
        self.update_thumb_pos();
        self
    }

    /// Sets the maximum value, default 100.
    #[must_use]
    pub fn max(mut self, max: f32) -> Self {
        self.max = max;
        self.update_thumb_pos();
        self
    }

    /// Sets the step, default 1. A step that is not a positive finite number makes the
    /// slider continuous.
    #[must_use]
    pub fn step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }

    /// Sets the starting value, default 0.
    #[must_use]
    pub fn default_value(mut self, value: impl Into<SliderValue>) -> Self {
        self.value = value.into();
        self.update_thumb_pos();
        self
    }

    /// Sets the value. Emits no event. A value outside the range stays as it is, and its thumb
    /// stands at the nearer end.
    pub fn set_value(
        &mut self,
        value: impl Into<SliderValue>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.value = value.into();
        self.update_thumb_pos();
        cx.notify();
    }

    /// The value.
    #[must_use]
    pub fn value(&self) -> SliderValue {
        self.value
    }

    /// The minimum value.
    #[must_use]
    pub fn min_value(&self) -> f32 {
        self.min
    }

    /// The maximum value.
    #[must_use]
    pub fn max_value(&self) -> f32 {
        self.max
    }

    /// The step.
    #[must_use]
    pub fn step_value(&self) -> f32 {
        self.step
    }

    /// How far an assistive technology's Increment and Decrement move a thumb, and the step
    /// reported to it: the step, or a hundredth of the range for a continuous slider.
    #[must_use]
    pub fn accessibility_step(&self) -> f32 {
        if is_step(self.step) {
            self.step
        } else {
            (self.max - self.min) / 100.
        }
    }

    /// Where the thumbs stand, from 0 to 1.
    #[doc(hidden)]
    #[must_use]
    pub fn percentage(&self) -> Range<f32> {
        self.percentage.clone()
    }

    /// The value at `percentage` of the way from `min` to `max`.
    fn percentage_to_value(&self, percentage: f32) -> f32 {
        self.min + (self.max - self.min) * percentage
    }

    /// How far `value` is from `min` toward `max`, from 0 to 1 inside the range.
    fn value_to_percentage(&self, value: f32) -> f32 {
        let range = self.max - self.min;
        if range <= 0. {
            0.
        } else {
            (value - self.min) / range
        }
    }

    fn update_thumb_pos(&mut self) {
        // Not `clamp`: while a builder is between its `min` and `max`, `min` can stand above
        // `max`, where `clamp` panics.
        let inside = |value: f32| value.min(self.max).max(self.min);
        self.percentage = match self.value {
            SliderValue::Single(value) => 0.0..self.value_to_percentage(inside(value)),
            SliderValue::Range(start, end) => {
                self.value_to_percentage(inside(start))..self.value_to_percentage(inside(end))
            }
        };
    }

    /// Moves a thumb to the pointer at `position`, on its step, and emits
    /// [`SliderEvent::Change`].
    #[doc(hidden)]
    pub fn update_value_by_position(
        &mut self,
        axis: Axis,
        position: Point<Pixels>,
        is_start: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dragging = true;
        let percentage = position_percentage(self.bounds, axis, position);
        let percentage = if is_start {
            percentage.clamp(0., self.percentage.end)
        } else {
            percentage.clamp(self.percentage.start, 1.)
        };
        let value = snap_to_step(
            self.percentage_to_value(percentage),
            self.min,
            self.max,
            self.step,
        );
        if is_start {
            self.value.set_start(value);
        } else {
            self.value.set_end(value);
        }
        // The thumb stands at the value, on its step, not at the pointer.
        self.update_thumb_pos();
        cx.emit(SliderEvent::Change(self.value));
        cx.notify();
    }

    /// Moves the end thumb or, with `start`, a range's start thumb by `delta`, as a key and
    /// an assistive technology's Increment and Decrement do, and emits
    /// [`SliderEvent::Change`] then [`SliderEvent::Release`] if it moved. The thumb lands
    /// on the step grid counted from `min` and stops at the other thumb and at the ends.
    #[doc(hidden)]
    pub fn step_thumb(
        &mut self,
        start: bool,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A NaN never equals itself, so it would read as a change below.
        if !steppable(self.value, self.min, self.max) {
            return;
        }
        let value = step_thumb(self.value, start, delta, self.min, self.max, self.step);
        self.commit_thumb_value(value, window, cx);
    }

    fn handle_accessibility_set_value(
        &mut self,
        data: Option<&ActionData>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ActionData::NumericValue(target)) = data else {
            return;
        };
        if !target.is_finite() || !steppable(self.value, self.min, self.max) {
            return;
        }
        let value = thumb_value_at(
            self.value,
            false,
            *target as f32,
            self.min,
            self.max,
            self.step,
        );
        self.commit_thumb_value(value, window, cx);
    }

    fn commit_thumb_value(
        &mut self,
        value: SliderValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if value != self.value {
            self.set_value(value, window, cx);
            cx.emit(SliderEvent::Change(value));
            // A keyboard or accessibility adjustment is a complete gesture.
            cx.emit(SliderEvent::Release(value));
        }
    }

    /// Whether `position` is closer to the range start thumb than to the end thumb.
    fn is_nearer_start(&self, axis: Axis, position: Point<Pixels>) -> bool {
        let size = self.bounds.size.along(axis);
        let along = offset_along(self.bounds, axis, position);
        let center =
            ((self.percentage.end - self.percentage.start) / 2. + self.percentage.start) * size;
        along < center
    }

    /// Emits [`SliderEvent::Release`] if a press or drag was under way. Called on mouse up
    /// both inside and outside the slider.
    #[doc(hidden)]
    pub fn handle_release(&mut self, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        self.dragging = false;
        cx.emit(SliderEvent::Release(self.value));
    }

    fn set_bounds(&mut self, bounds: Bounds<Pixels>) {
        self.bounds = bounds;
    }
}

impl EventEmitter<SliderEvent> for SliderState {}

/// How far `position` is from the minimum end of `bounds`: the left of a horizontal slider or
/// the bottom of a vertical one.
fn offset_along(bounds: Bounds<Pixels>, axis: Axis, position: Point<Pixels>) -> Pixels {
    match axis {
        Axis::Vertical => bounds.bottom() - position.y,
        Axis::Horizontal => position.x - bounds.left(),
    }
}

/// Where `position` falls along `bounds`, from 0 at the minimum end to 1 at the maximum.
fn position_percentage(bounds: Bounds<Pixels>, axis: Axis, position: Point<Pixels>) -> f32 {
    let total = bounds.size.along(axis);
    if total <= px(0.) {
        return 0.;
    }
    offset_along(bounds, axis, position).clamp(px(0.), total) / total
}

/// Steps Page Up and Page Down move the thumb.
const PAGE_STEPS: f32 = 10.;

/// How far a key moves the thumb: an arrow `step`, Page Up and Page Down ten of them, Home
/// and End the whole `range`. `None` for any other key and for a key held with a modifier.
fn key_delta(keystroke: &Keystroke, step: f32, range: f32) -> Option<f32> {
    if keystroke.modifiers.modified() {
        return None;
    }
    match keystroke.key.as_str() {
        "right" | "up" => Some(step),
        "left" | "down" => Some(-step),
        "pageup" => Some(step * PAGE_STEPS),
        "pagedown" => Some(-step * PAGE_STEPS),
        "home" => Some(-range),
        "end" => Some(range),
        _ => None,
    }
}

/// Whether `step` divides the range into steps: a positive finite number.
fn is_step(step: f32) -> bool {
    step > 0. && step.is_finite()
}

/// `value` on the nearest step counted from `min`, kept inside the range. A step that is
/// not a positive finite number leaves the value continuous.
fn snap_to_step(value: f32, min: f32, max: f32, step: f32) -> f32 {
    if !is_step(step) {
        return value;
    }
    // An end stays an end even when the grid counted from `min` does not land on it: rounding
    // `max` down would leave it unreachable by a drag or by End, and a range narrower than one
    // step would never leave `min`.
    if value <= min || value >= max {
        return value.min(max).max(min);
    }
    (min + ((value - min) / step).round() * step)
        .min(max)
        .max(min)
}

/// Whether `value` can be stepped inside `min..=max`: not for a NaN value or bound, a `min`
/// above `max`, or a range whose start is past its end.
fn steppable(value: SliderValue, min: f32, max: f32) -> bool {
    let (start, end) = (value.start(), value.end());
    min <= max && !start.is_nan() && !end.is_nan() && (!value.is_range() || start <= end)
}

/// `value` with its end, or with `start` a range's start, moved by `delta` and snapped to
/// `step` counted from `min`, inside `min..=max` and without passing the other thumb. A value
/// that is not [`steppable`] comes back unchanged.
fn step_thumb(
    value: SliderValue,
    start: bool,
    delta: f32,
    min: f32,
    max: f32,
    step: f32,
) -> SliderValue {
    if !steppable(value, min, max) {
        return value;
    }
    let current = if start && value.is_range() {
        value.start()
    } else {
        value.end()
    };
    thumb_value_at(value, start, current + delta, min, max, step)
}

/// `value` with its end, or with `start` a range's start, at `target` snapped to the step.
fn thumb_value_at(
    mut value: SliderValue,
    start: bool,
    target: f32,
    min: f32,
    max: f32,
    step: f32,
) -> SliderValue {
    let next = snap_to_step(target, min, max, step).min(max).max(min);
    if start && value.is_range() {
        value.set_start(next);
    } else {
        value.set_end(next);
    }
    value
}
