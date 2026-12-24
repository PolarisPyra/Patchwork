//! How a scrollbar paints a bar and answers the pointer: hover, drag and a click on the track.
//!
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    App, Bounds, CursorStyle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    ScrollEvent, TouchDragEvent, TouchPhase, Window, fill, point,
};
use quilt_seam::ScrollbarMode;

use super::{AxisPrepaint, MAX_FPS, Scrollbar, visibility_translation};
use crate::scroll::state::ScrollbarState;

impl Scrollbar {
    /// Paints one bar and registers its listeners.
    pub(super) fn paint_axis(
        &self,
        bar: &AxisPrepaint,
        state: &ScrollbarState,
        mode: ScrollbarMode,
        hitbox_bounds: Bounds<Pixels>,
        window: &mut Window,
        _: &mut App,
    ) {
        let axis = bar.axis;
        let thumb_bounds = bar.thumb_bounds;
        let geometry = bar.geometry;
        let visible = bar.requested || bar.opacity > 0.0;
        let view = window.current_view();
        let drag_interval = Duration::from_secs_f64(1. / MAX_FPS);
        let fill_bounds = bar.thumb_fill_bounds + visibility_translation(axis, bar.position);
        let radius = bar
            .look
            .radius
            .min(fill_bounds.size.width / 2.)
            .min(fill_bounds.size.height / 2.);
        let color = bar.look.color.opacity(bar.opacity);

        window.set_cursor_style(CursorStyle::default(), &bar.bar_hitbox);
        window.paint_layer(|window| {
            window.paint_quad(fill(fill_bounds, color).corner_radii(radius));
        });

        window.on_mouse_event({
            let state = state.clone();
            let handle = Rc::clone(&self.handle);
            move |event: &ScrollEvent, phase, _, cx| {
                if phase.bubble() && hitbox_bounds.contains(&event.position) {
                    // The area may move on this turn after this sees it; the next frame takes
                    // that as the user's scroll.
                    state.wheel_turned();
                }
                if phase.bubble()
                    && hitbox_bounds.contains(&event.position)
                    && handle.offset() != state.get().last_scroll_offset
                {
                    state.set(
                        state
                            .get()
                            .with_last_scroll(handle.offset(), Some(Instant::now())),
                    );
                    cx.notify(view);
                }
            }
        });

        // A thumb follows the finger, unlike the content; take the touch before the window
        // turns it into wheel turns.
        window.on_mouse_event({
            let state = state.clone();
            let handle = Rc::clone(&self.handle);
            move |event: &TouchDragEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                if event.phase == TouchPhase::Started {
                    if !visible
                        || window.default_prevented()
                        || !thumb_bounds.contains(&event.start_position)
                    {
                        return;
                    }
                    handle.start_drag();
                    state.set(
                        state
                            .get()
                            .with_drag_pos(axis, event.start_position - thumb_bounds.origin),
                    );
                } else if state.get().dragged_axis != Some(axis) {
                    return;
                }
                if event.phase != TouchPhase::Cancelled {
                    handle.set_offset(geometry.drag_offset(
                        axis,
                        event.position,
                        state.get().drag_pos,
                        handle.offset(),
                    ));
                }
                if matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    handle.end_drag();
                    state.set(state.get().with_unset_drag_pos(Instant::now()));
                }
                window.prevent_default();
                cx.stop_propagation();
                if event.phase == TouchPhase::Moved {
                    state.notify_drag(Instant::now(), drag_interval, view, window, cx);
                } else {
                    cx.notify(view);
                }
            }
        });

        if visible {
            window.on_mouse_event({
                // The hitbox rather than the bounds, so a menu or dialog over the bar keeps the press.
                let bar_hitbox = bar.bar_hitbox.clone();
                let state = state.clone();
                let handle = Rc::clone(&self.handle);
                move |event: &MouseDownEvent, phase, window, cx| {
                    if !phase.bubble()
                        || event.button != MouseButton::Left
                        || !bar_hitbox.is_hovered(window)
                    {
                        return;
                    }
                    cx.stop_propagation();
                    if thumb_bounds.contains(&event.position) {
                        let grab = event.position - thumb_bounds.origin;
                        handle.start_drag();
                        state.set(state.get().with_drag_pos(axis, grab));
                        handle.set_offset(geometry.drag_offset(
                            axis,
                            event.position,
                            grab,
                            handle.offset(),
                        ));
                    } else {
                        // A click on the track centers the thumb on the click.
                        let center = point(geometry.length / 2., geometry.length / 2.);
                        handle.set_offset(geometry.drag_offset(
                            axis,
                            event.position,
                            center,
                            handle.offset(),
                        ));
                    }
                    cx.notify(view);
                }
            });
        }

        window.on_mouse_event({
            let bar_hitbox = bar.bar_hitbox.clone();
            let state = state.clone();
            let handle = Rc::clone(&self.handle);
            move |event: &MouseMoveEvent, _, window, cx| {
                let mut notify = false;
                // Hovering a bar that shows, or a hover-mode bar, holds it visible.
                let bar_hovered = bar_hitbox.is_hovered(window);
                if bar_hovered && (mode == ScrollbarMode::Hover || visible) {
                    notify |= state.get().hovered_axis != Some(axis);
                    state.set(state.get().with_hovered(Some(axis), Instant::now()));
                } else if state.get().hovered_axis == Some(axis) {
                    state.set(state.get().with_hovered(None, Instant::now()));
                    notify = true;
                }
                if mode.tracks_thumb_hover(visible)
                    && bar_hovered
                    && thumb_bounds.contains(&event.position)
                {
                    if state.get().hovered_on_thumb != Some(axis) {
                        state.set(state.get().with_hovered_on_thumb(Some(axis)));
                        notify = true;
                    }
                } else if state.get().hovered_on_thumb == Some(axis) {
                    state.set(state.get().with_hovered_on_thumb(None));
                    notify = true;
                }

                if state.get().dragged_axis == Some(axis) && event.dragging() {
                    // So the drag doesn't select text or start anything else.
                    cx.stop_propagation();
                    let offset = geometry.drag_offset(
                        axis,
                        event.position,
                        state.get().drag_pos,
                        handle.offset(),
                    );
                    if handle.offset() != offset {
                        handle.set_offset(offset);
                        notify = true;
                    }
                    if notify {
                        state.notify_drag(Instant::now(), drag_interval, view, window, cx);
                    }
                    return;
                }
                if notify {
                    cx.notify(view);
                }
            }
        });

        window.on_mouse_event({
            let state = state.clone();
            let handle = Rc::clone(&self.handle);
            move |event: &MouseUpEvent, phase, _, cx| {
                if phase.bubble()
                    && event.button == MouseButton::Left
                    && state.get().dragged_axis == Some(axis)
                {
                    handle.set_offset(geometry.drag_offset(
                        axis,
                        event.position,
                        state.get().drag_pos,
                        handle.offset(),
                    ));
                    handle.end_drag();
                    state.set(state.get().with_unset_drag_pos(Instant::now()));
                    cx.notify(view);
                }
            }
        });
    }
}
