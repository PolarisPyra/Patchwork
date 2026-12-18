//! The unstyled parts of a slider: the root that takes focus, keys and accessibility actions,
//! the track that takes clicks and drags, the indicator whose bounds map the pointer to a
//! value, and a draggable thumb. The caller draws each.
//!
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    AccessibleAction, AnyElement, App, AppContext as _, Axis, Context, Div, DragMoveEvent, Empty,
    Entity, EntityId, FocusHandle, HitboxBehavior, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, Orientation, ParentElement, Render, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, StyleRefinement, Styled, TouchDragEvent, TouchPhase,
    Window, canvas, div, prelude::FluentBuilder as _,
};

use super::{SliderState, TouchDrag, key_delta};

/// What a thumb's drag carries: its slider and whether it is a range's start thumb.
#[derive(Clone)]
struct DragThumb(EntityId, bool);

impl Render for DragThumb {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// What a drag along the track carries: its slider.
#[derive(Clone)]
struct DragSlider(EntityId);

impl Render for DragSlider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// An unstyled slider root: its accessibility node, and the keys while it holds focus.
///
/// The caller gives it a [`SliderTrack`] holding a [`SliderIndicator`] and thumbs.
#[derive(IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    axis: Axis,
    accessibility_label: Option<SharedString>,
    focus: Option<FocusHandle>,
    base: Div,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for Slider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Slider")
            .field("state", &self.state.entity_id())
            .field("axis", &self.axis)
            .field("accessibility_label", &self.accessibility_label)
            .finish_non_exhaustive()
    }
}

impl Slider {
    /// A horizontal slider root over `state`.
    #[must_use]
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            accessibility_label: None,
            focus: None,
            base: div(),
            children: Vec::new(),
        }
    }

    /// Lays the slider out across.
    #[must_use]
    pub fn horizontal(self) -> Self {
        self.axis(Axis::Horizontal)
    }

    /// Lays the slider out upright, its lowest value at the bottom.
    #[must_use]
    pub fn vertical(self) -> Self {
        self.axis(Axis::Vertical)
    }

    /// Lays the slider out along `axis`.
    #[must_use]
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    /// Sets the label exposed to accessibility clients.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Makes the slider's accessibility node focusable with `focus`, so keyboard focus and
    /// assistive technology land on the slider. While it has focus, the arrow keys move the
    /// end thumb a step, Page Up and Page Down ten steps, and Home and End to the ends.
    #[must_use]
    pub fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }
}

impl ParentElement for Slider {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Slider {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let axis = self.axis;
        let entity_id = self.state.entity_id();
        let state = self.state.read(cx);
        let (value, min, max, step) = (
            state.value().end(),
            state.min_value(),
            state.max_value(),
            state.accessibility_step(),
        );
        let slider = self.state.clone();
        let up = window.listener_for(&slider, |state, _, _, cx| state.handle_release(cx));
        let up_out = window.listener_for(&slider, |state, _, _, cx| state.handle_release(cx));

        self.base
            .id(("slider", entity_id))
            .when_some(self.focus, |this, focus| this.track_focus(&focus))
            .role(Role::Slider)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .aria_numeric_value(f64::from(value))
            .aria_min_numeric_value(f64::from(min))
            .aria_max_numeric_value(f64::from(max))
            .aria_numeric_value_step(f64::from(step))
            .aria_orientation(match axis {
                Axis::Vertical => Orientation::Vertical,
                Axis::Horizontal => Orientation::Horizontal,
            })
            .on_a11y_action(AccessibleAction::Increment, {
                let state = slider.clone();
                move |_, window, cx| {
                    state.update(cx, |state, cx| {
                        state.step_thumb(false, state.accessibility_step(), window, cx);
                    });
                }
            })
            .on_a11y_action(AccessibleAction::Decrement, {
                let state = slider.clone();
                move |_, window, cx| {
                    state.update(cx, |state, cx| {
                        state.step_thumb(false, -state.accessibility_step(), window, cx);
                    });
                }
            })
            .on_a11y_action(AccessibleAction::SetValue, {
                let state = slider.clone();
                move |data, window, cx| {
                    state.update(cx, |state, cx| {
                        state.handle_accessibility_set_value(data, window, cx);
                    });
                }
            })
            // Keys reach the slider only while its `track_focus` handle has focus.
            .on_key_down({
                let state = slider.clone();
                move |event: &KeyDownEvent, window, cx| {
                    state.update(cx, |state, cx| {
                        let step = state.accessibility_step();
                        let range = state.max - state.min;
                        let Some(delta) = key_delta(&event.keystroke, step, range) else {
                            return;
                        };
                        state.step_thumb(false, delta, window, cx);
                        cx.stop_propagation();
                    });
                }
            })
            .on_mouse_up(MouseButton::Left, up)
            .on_mouse_up_out(MouseButton::Left, up_out)
            .children(self.children)
    }
}

/// An unstyled track: a click on it moves the nearer thumb there, and a drag along it moves a
/// single value's thumb.
#[derive(IntoElement)]
pub struct SliderTrack {
    state: Entity<SliderState>,
    axis: Axis,
    base: Div,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for SliderTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SliderTrack")
            .field("state", &self.state.entity_id())
            .field("axis", &self.axis)
            .finish_non_exhaustive()
    }
}

impl SliderTrack {
    /// A horizontal track over `state`.
    #[must_use]
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            base: div(),
            children: Vec::new(),
        }
    }

    /// Reads the pointer along `axis`, as the slider is laid out.
    #[must_use]
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }
}

impl ParentElement for SliderTrack {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for SliderTrack {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for SliderTrack {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.base.interactivity()
    }
}

impl RenderOnce for SliderTrack {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let axis = self.axis;
        let entity_id = self.state.entity_id();
        let is_range = self.state.read(cx).value().is_range();
        let touch_layer = touch_layer(self.state.clone(), axis, is_range);
        self.base
            .id("slider-bar-container")
            .children(self.children)
            .child(touch_layer)
            .on_mouse_down(
                MouseButton::Left,
                window.listener_for(
                    &self.state,
                    move |state, event: &MouseDownEvent, window, cx| {
                        let is_start = is_range && state.is_nearer_start(axis, event.position);
                        state.update_value_by_position(axis, event.position, is_start, window, cx);
                    },
                ),
            )
            .when(!is_range, |this| {
                this.on_drag(DragSlider(entity_id), |drag, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| drag.clone())
                })
                .on_drag_move(window.listener_for(
                    &self.state,
                    move |state, event: &DragMoveEvent<DragSlider>, window, cx| {
                        let DragSlider(id) = event.drag(cx);
                        if *id == entity_id {
                            state.update_value_by_position(
                                axis,
                                event.event.position,
                                false,
                                window,
                                cx,
                            );
                        }
                    },
                ))
            })
    }
}

/// A layer over the track that claims a finger drag starting on it.
///
/// GPUI routes a finger drag to [`TouchDragEvent`] (claimed with `prevent_default`) or to
/// scrolling; `on_drag` is mouse-only.
fn touch_layer(state: Entity<SliderState>, axis: Axis, is_range: bool) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                state.update(cx, |state, cx| {
                    if event.phase == TouchPhase::Started {
                        // A drag whose end never arrived (the slider was not painted) ends
                        // when another begins.
                        if state.touch_drag.take().is_some() {
                            state.handle_release(cx);
                        }
                        // The hitbox, not the bounds, so a layer covering the track keeps its
                        // own drags.
                        if window.default_prevented() || !hitbox.is_hovered(window) {
                            return;
                        }
                        window.prevent_default();
                        let is_start =
                            is_range && state.is_nearer_start(axis, event.start_position);
                        state.touch_drag = Some(TouchDrag {
                            start_position: event.start_position,
                            is_start,
                        });
                    }
                    let Some(drag) = state.touch_drag else {
                        return;
                    };
                    if drag.start_position != event.start_position {
                        return;
                    }
                    cx.stop_propagation();
                    match event.phase {
                        TouchPhase::Started | TouchPhase::Moved => {
                            state.update_value_by_position(
                                axis,
                                event.position,
                                drag.is_start,
                                window,
                                cx,
                            );
                        }
                        TouchPhase::Ended | TouchPhase::Cancelled => {
                            state.touch_drag = None;
                            state.handle_release(cx);
                        }
                    }
                });
            });
        },
    )
    .absolute()
    .size_full()
}

/// An unstyled bar whose drawn bounds map the pointer to a value: its ends are the slider's.
#[derive(IntoElement)]
pub struct SliderIndicator {
    state: Entity<SliderState>,
    base: Div,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for SliderIndicator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SliderIndicator")
            .field("state", &self.state.entity_id())
            .finish_non_exhaustive()
    }
}

impl SliderIndicator {
    /// The bar of `state`.
    #[must_use]
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            base: div(),
            children: Vec::new(),
        }
    }
}

impl ParentElement for SliderIndicator {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for SliderIndicator {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for SliderIndicator {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for SliderIndicator {}

impl RenderOnce for SliderIndicator {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let state = self.state;
        // A layer the size of the bar records its bounds as it is laid out. Only when they
        // moved: an update while the window draws would render every view that reads the
        // state again.
        let bounds_probe = canvas(
            move |bounds, _, cx| {
                if state.read(cx).bounds != bounds {
                    state.update(cx, |state, _| state.set_bounds(bounds));
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .size_full();
        self.base
            .id("slider-bar")
            .child(bounds_probe)
            .children(self.children)
    }
}

/// An unstyled thumb that moves its value while dragged.
#[derive(IntoElement)]
pub struct SliderThumb {
    state: Entity<SliderState>,
    axis: Axis,
    start: bool,
    base: Div,
    children: Vec<AnyElement>,
}

impl std::fmt::Debug for SliderThumb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SliderThumb")
            .field("state", &self.state.entity_id())
            .field("axis", &self.axis)
            .field("start", &self.start)
            .finish_non_exhaustive()
    }
}

impl SliderThumb {
    /// The end thumb of `state`, dragged across.
    #[must_use]
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            start: false,
            base: div(),
            children: Vec::new(),
        }
    }

    /// Reads the drag along `axis`, as the slider is laid out.
    #[must_use]
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    /// Makes this a range's start thumb when `start` is true.
    #[must_use]
    pub fn start(mut self, start: bool) -> Self {
        self.start = start;
        self
    }
}

impl ParentElement for SliderThumb {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for SliderThumb {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for SliderThumb {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for SliderThumb {}

impl RenderOnce for SliderThumb {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let entity_id = self.state.entity_id();
        let axis = self.axis;
        let start = self.start;
        self.base
            .id(("slider-thumb", u32::from(start)))
            .children(self.children)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_drag(DragThumb(entity_id, start), |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            })
            .on_drag_move(window.listener_for(
                &self.state,
                move |state, event: &DragMoveEvent<DragThumb>, window, cx| {
                    let DragThumb(id, start) = event.drag(cx);
                    if *id == entity_id {
                        state.update_value_by_position(
                            axis,
                            event.event.position,
                            *start,
                            window,
                            cx,
                        );
                    }
                },
            ))
    }
}
