//! Scrolls the transcript while a text selection is dragged past its top or bottom edge, so a
//! selection reaches messages out of view.
//!
//! gpui-kit scrolls a selection drag only while the row the drag began in is still laid out. The
//! transcript lays out rows near the view alone, so a long drag stopped scrolling once that row
//! went out of reach, and the selection stuck at the edge of the view. This drives the scroll
//! from the pointer's distance past the edge, and after each step moves the selection's end to
//! the text just inside that edge.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::base::{AutoScroll, TextSelection};
use gpui::{
    Bounds, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, Task, Window, canvas, point, prelude::*, px,
};
use patchwork_ui::MeasuredList;

/// How often the transcript steps while the pointer is held past an edge: once a frame at 60 Hz,
/// the rate gpui-kit's own drag scroll uses.
const TICK: Duration = Duration::from_millis(16);

/// How far inside the edge the selection's end is held after each step.
///
/// Past gpui-kit's 16px edge zone, so its own drag scroll stops instead of adding to this one.
const HOLD_INSET: Pixels = px(20.);

/// One transcript's drag scroll, shared by the listeners each frame paints.
#[derive(Clone, Debug, Default)]
pub(crate) struct DragScroll(Rc<RefCell<State>>);

#[derive(Debug, Default)]
struct State {
    /// The transcript's rows, as last painted.
    bounds: Bounds<Pixels>,
    /// A left press in the transcript began the current drag.
    armed: bool,
    /// Pixels per step, positive down; `None` while the pointer is within the edges.
    delta: Option<Pixels>,
    /// Where the pointer last was, in the window.
    pointer: Point<Pixels>,
    modifiers: Modifiers,
    /// Set while a step replays the pointer, so that move is not read as the pointer's.
    replaying: bool,
    task: Option<Task<()>>,
}

impl State {
    fn stop(&mut self) {
        self.delta = None;
        self.task = None;
    }

    /// Where the selection's end goes after a step: just inside the edge being scrolled past.
    fn hold_point(&self, delta: Pixels) -> Point<Pixels> {
        let b = self.bounds;
        let x = self
            .pointer
            .x
            .clamp(b.left() + px(1.), (b.right() - px(1.)).max(b.left()));
        let y = if delta < px(0.) {
            (b.top() + HOLD_INSET).min(b.bottom())
        } else {
            (b.bottom() - HOLD_INSET).max(b.top())
        };
        point(x, y)
    }
}

/// How fast to scroll for a pointer at `y`: only once it is past an edge of `bounds`, at the
/// speeds gpui-kit's drag scroll ramps through.
fn delta_for(y: Pixels, bounds: Bounds<Pixels>) -> Option<Pixels> {
    if y < bounds.top() || y > bounds.bottom() {
        AutoScroll::compute_delta(y, bounds)
    } else {
        None
    }
}

impl DragScroll {
    /// An element over the transcript's rows that listens for selection drags past its edges.
    pub(crate) fn layer(&self, list: MeasuredList) -> impl IntoElement + use<> {
        let this = self.clone();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| this.listen(bounds, list.clone(), window),
        )
        .absolute()
        .size_full()
    }

    fn listen(&self, bounds: Bounds<Pixels>, list: MeasuredList, window: &mut Window) {
        self.0.borrow_mut().bounds = bounds;

        let state = Rc::clone(&self.0);
        window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
            if phase.capture() && event.button == MouseButton::Left {
                let mut state = state.borrow_mut();
                state.armed = state.bounds.contains(&event.position);
                state.stop();
            }
        });

        let state = Rc::clone(&self.0);
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
            if phase.capture() {
                let mut state = state.borrow_mut();
                state.armed = false;
                state.stop();
            }
        });

        let this = self.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.capture() || this.0.borrow().replaying {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                let mut state = this.0.borrow_mut();
                state.armed = false;
                state.stop();
                return;
            }
            if !this.0.borrow().armed
                || cx.has_active_drag()
                || list.state().is_scrollbar_dragging()
                || !TextSelection::has_selection(window, cx)
            {
                this.0.borrow_mut().stop();
                return;
            }
            let mut state = this.0.borrow_mut();
            state.pointer = event.position;
            state.modifiers = event.modifiers;
            state.delta = delta_for(event.position.y, state.bounds);
            if state.delta.is_none() {
                state.task = None;
            } else if state.task.is_none() {
                state.task = Some(this.run(list.clone(), window, cx));
            }
        });
    }

    /// Steps the scroll until the pointer comes back within the edges or lets go.
    fn run(&self, list: MeasuredList, window: &Window, cx: &gpui::App) -> Task<()> {
        let state = Rc::downgrade(&self.0);
        window.spawn(cx, async move |cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let Some(state) = state.upgrade() else { break };
                let (delta, at, modifiers) = {
                    let s = state.borrow();
                    let Some(delta) = s.delta else { break };
                    (delta, s.hold_point(delta), s.modifiers)
                };
                list.scroll_by(delta);
                let stepped = cx.update(|window, cx| {
                    // The selection's end follows to the text now at the edge, as if the pointer
                    // had moved there.
                    state.borrow_mut().replaying = true;
                    window.dispatch_event(
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: at,
                            pressed_button: Some(MouseButton::Left),
                            modifiers,
                        }),
                        cx,
                    );
                    state.borrow_mut().replaying = false;
                    window.refresh();
                });
                if stepped.is_err() {
                    break;
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use gpui::size;

    use super::*;

    #[test]
    fn scrolls_only_past_an_edge() {
        let bounds = Bounds::new(point(px(0.), px(100.)), size(px(200.), px(400.)));
        assert_eq!(delta_for(px(105.), bounds), None);
        assert_eq!(delta_for(px(495.), bounds), None);
        assert!(delta_for(px(90.), bounds).is_some_and(|d| d < px(0.)));
        assert!(delta_for(px(510.), bounds).is_some_and(|d| d > px(0.)));
    }

    #[test]
    fn holds_the_end_inside_the_edge_it_scrolls_past() {
        let state = State {
            bounds: Bounds::new(point(px(0.), px(100.)), size(px(200.), px(400.))),
            pointer: point(px(500.), px(40.)),
            ..State::default()
        };
        assert_eq!(state.hold_point(px(-12.)), point(px(199.), px(120.)));
        assert_eq!(state.hold_point(px(12.)), point(px(199.), px(480.)));
    }
}
