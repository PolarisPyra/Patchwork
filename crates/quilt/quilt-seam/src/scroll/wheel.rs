//! Which scroll area a wheel turn moves when areas sit inside one another.
//!
//! GPUI's own scroll areas each take every wheel turn over them, so an area inside another would
//! move both. [`ScrollWheel`] gives the turn to the innermost area that can still move that way,
//! and passes it outward once that area is at its edge, as nested scroll views do on the web and
//! on macOS. Adapted from gpui-base 1.0's `ScrollBounce` and `ScrollableMask` (Apache-2.0),
//! without their overscroll bounce.

// Rust guideline compliant 2026-10-09

use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
    time::Instant,
};

use gpui::{
    AnyElement, App, Bounds, ContentMask, DispatchPhase, Element, ElementId, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, OngoingScroll, Pixels,
    Point, ScrollDelta, ScrollEvent, TouchPhase, Window,
};

use super::{ScrollbarHandle, max_scroll};

/// Called after a wheel turn moved the area.
type OnScroll = Rc<dyn Fn(&mut Window, &mut App)>;

thread_local! {
    /// When a wheel turn last moved one of these areas.
    static LAST_TURN: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// When a wheel turn last moved a [`ScrollWheel`] area.
///
/// An area takes its turn before the listeners painted after it see it, so a scrollbar over
/// the area reads this, with the pointer's place, to tell the user's scroll from the area
/// moving by itself.
#[must_use]
pub fn last_wheel_turn() -> Option<Instant> {
    LAST_TURN.with(Cell::get)
}

/// A scroll area's wheel handling: it takes a vertical wheel turn while it can move that way.
///
/// Wraps the element that scrolls, such as a `div` with `overflow_y_scroll` tracking
/// `handle`, or a `gpui::list` over a [`gpui::ListState`]. The areas inside it act first, so
/// the innermost area that can move takes the turn, clamped to its content; at its edge the turn
/// goes on to the areas around it. Sideways turns are left to the areas themselves.
pub struct ScrollWheel {
    id: ElementId,
    handle: Rc<dyn ScrollbarHandle>,
    child: AnyElement,
    vertical_wheel: bool,
    on_scroll: Option<OnScroll>,
}

impl fmt::Debug for ScrollWheel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScrollWheel")
            .field("id", &self.id)
            .field("vertical_wheel", &self.vertical_wheel)
            .finish_non_exhaustive()
    }
}

impl ScrollWheel {
    /// Wheel handling for `child`, which scrolls with `handle`.
    pub fn new<H: ScrollbarHandle + Clone>(
        id: impl Into<ElementId>,
        handle: &H,
        child: impl IntoElement,
    ) -> Self {
        Self {
            id: id.into(),
            handle: Rc::new(handle.clone()),
            child: child.into_any_element(),
            vertical_wheel: false,
            on_scroll: None,
        }
    }

    /// Lets a plain mouse wheel, which only turns vertically, scroll a sideways-only area.
    ///
    /// Once the area can't move that way the turn goes on to the areas around it, so a page
    /// still scrolls past a strip of tabs. Trackpads and sideways wheels are left to the area.
    #[must_use]
    pub fn vertical_wheel(mut self, enabled: bool) -> Self {
        self.vertical_wheel = enabled;
        self
    }

    /// Calls `handler` after a wheel turn moved the area.
    #[must_use]
    pub fn on_scroll(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_scroll = Some(Rc::new(handler));
        self
    }
}

/// Whether an area at `offset_y`, with `max` to scroll, takes a vertical move of `dy`.
///
/// It does while it has room that way. A packet that moves neither way, such as a trackpad
/// gesture's start or end, goes to the innermost area that can scroll at all.
#[must_use]
pub fn takes_wheel(dy: Pixels, offset_y: Pixels, max: Pixels) -> bool {
    if max <= Pixels::ZERO {
        return false;
    }
    dy == Pixels::ZERO
        || (dy < Pixels::ZERO && offset_y > -max)
        || (dy > Pixels::ZERO && offset_y < Pixels::ZERO)
}

/// The offset a plain wheel's vertical turn of `dy` gives a sideways-only area, if it moves.
#[must_use]
pub fn sideways_wheel(offset: Point<Pixels>, dy: Pixels, max_x: Pixels) -> Option<Point<Pixels>> {
    let current = offset.x.clamp(-max_x, Pixels::ZERO);
    let next = (current + dy).clamp(-max_x, Pixels::ZERO);
    (next != current).then_some(Point { x: next, ..offset })
}

impl Element for ScrollWheel {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Rc<RefCell<OngoingScroll>>);

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        // Under the child's own hitboxes, so pointing at the content still reaches it.
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let ongoing = id.map_or_else(Rc::default, |id| {
            window.with_element_state(id, |state: Option<Rc<RefCell<OngoingScroll>>>, _| {
                let state = state.unwrap_or_default();
                (Rc::clone(&state), state)
            })
        });
        self.child.prepaint(window, cx);
        (hitbox, ongoing)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        (hitbox, ongoing): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx);
        });
        // Registered after the child paints: capture listeners run in the order they were
        // registered, so the areas inside act first, and taking the turn here, before GPUI's
        // own areas see it in the bubble phase, keeps the areas around from moving too.
        let hitbox = hitbox.clone();
        let ongoing = Rc::clone(ongoing);
        let handle = Rc::clone(&self.handle);
        let vertical_wheel = self.vertical_wheel;
        let on_scroll = self.on_scroll.clone();
        let view = window.current_view();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                return;
            }
            let mut delta = event.delta.pixel_delta(window.line_height());
            let max = max_scroll(handle.as_ref());
            let offset = handle.offset();
            let next = if vertical_wheel
                && let ScrollDelta::Lines(lines) = event.delta
                && lines.x == 0.
                && lines.y != 0.
                && lines.y.is_finite()
            {
                sideways_wheel(offset, delta.y, max.width)
            } else {
                if event.delta.precise() {
                    ongoing.borrow_mut().filter(&mut delta, event.touch_phase);
                } else if event.touch_phase == TouchPhase::Started {
                    *ongoing.borrow_mut() = OngoingScroll::default();
                }
                if delta.x.abs() > delta.y.abs() || !takes_wheel(delta.y, offset.y, max.height) {
                    return;
                }
                let y = (offset.y + delta.y).clamp(-max.height, Pixels::ZERO);
                Some(Point { y, ..offset })
            };
            let Some(next) = next else {
                return;
            };
            cx.stop_propagation();
            if next != offset {
                LAST_TURN.with(|turn| turn.set(Some(Instant::now())));
                handle.set_offset(next);
                cx.notify(view);
                if let Some(handler) = &on_scroll {
                    handler(window, cx);
                }
            }
        });
    }
}
