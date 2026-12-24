//! What a scrollbar remembers between frames: hover, drag, the last scroll and its motion.
//!
//! Adapted from gpui-base 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{App, Axis, EntityId, Pixels, Point, Window, point, px};
use quilt_seam::{Visibility, WidthAnimation};

/// A scrollbar's state, shared by its listeners and its next frame.
#[derive(Debug, Clone)]
pub(super) struct ScrollbarState(Rc<Cell<Inner>>, Rc<Cell<Option<Instant>>>);

/// One frame's copy of a scrollbar's state.
#[derive(Debug, Clone, Copy)]
pub(super) struct Inner {
    /// The axis whose bar the pointer is over.
    pub hovered_axis: Option<Axis>,
    /// The axis whose thumb the pointer is over.
    pub hovered_on_thumb: Option<Axis>,
    /// The axis whose thumb is being dragged.
    pub dragged_axis: Option<Axis>,
    /// Where the drag took hold of the thumb, from the thumb's start.
    pub drag_pos: Point<Pixels>,
    /// The offset the bar last saw.
    pub last_scroll_offset: Point<Pixels>,
    /// When the area last moved, or the bar was last touched; it holds the bar visible.
    pub last_scroll_time: Option<Instant>,
    /// When a drag last redrew the view.
    last_update: Instant,
    /// Whether a drag's trailing redraw is waiting.
    drag_update_scheduled: bool,
    /// Counts drags, so a trailing redraw from an earlier one is dropped.
    drag_update_generation: u64,
    /// Whether a timer will redraw the view when the idle hold runs out.
    pub idle_timer_scheduled: bool,
    /// Whether the bar shows, and how far through showing or hiding it is.
    pub visibility: Visibility,
    /// The vertical thumb's width.
    pub vertical_width: WidthAnimation,
    /// The horizontal thumb's width.
    pub horizontal_width: WidthAnimation,
}

impl Default for ScrollbarState {
    fn default() -> Self {
        let now = Instant::now();
        Self(
            Rc::new(Cell::new(Inner {
                hovered_axis: None,
                hovered_on_thumb: None,
                dragged_axis: None,
                drag_pos: point(px(0.), px(0.)),
                last_scroll_offset: point(px(0.), px(0.)),
                last_scroll_time: None,
                last_update: now,
                drag_update_scheduled: false,
                drag_update_generation: 0,
                idle_timer_scheduled: false,
                visibility: Visibility::hidden(now),
                vertical_width: WidthAnimation::new(now),
                horizontal_width: WidthAnimation::new(now),
            })),
            Rc::default(),
        )
    }
}

impl ScrollbarState {
    /// The state now.
    pub fn get(&self) -> Inner {
        self.0.get()
    }

    /// When a wheel turn over the area last came.
    pub fn wheel_time(&self) -> Option<Instant> {
        self.1.get()
    }

    /// A wheel turn came over the area now.
    pub fn wheel_turned(&self) {
        self.1.set(Some(Instant::now()));
    }

    /// Replaces the state.
    pub fn set(&self, inner: Inner) {
        self.0.set(inner);
    }

    /// Redraws `view` for a drag, at most once per `interval`.
    ///
    /// A move that comes sooner waits for a trailing redraw, so the newest position is always
    /// drawn and a fast pointer doesn't redraw the view more often than the screen does.
    pub fn notify_drag(
        &self,
        now: Instant,
        interval: Duration,
        view: EntityId,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut inner = self.get();
        if inner.drag_update_scheduled {
            return;
        }
        let elapsed = now.saturating_duration_since(inner.last_update);
        if elapsed >= interval {
            inner.last_update = now;
            self.set(inner);
            cx.notify(view);
            return;
        }
        inner.drag_update_scheduled = true;
        self.set(inner);
        let generation = inner.drag_update_generation;
        let delay = interval.saturating_sub(elapsed);
        let state = self.clone();
        window
            .spawn(cx, async move |cx| {
                cx.background_executor().timer(delay).await;
                let mut inner = state.get();
                // A release or a new drag replaces the waiting redraw.
                if !inner.drag_update_scheduled || inner.drag_update_generation != generation {
                    return;
                }
                inner.drag_update_scheduled = false;
                inner.last_update = Instant::now();
                state.set(inner);
                // The window may have closed meanwhile; then there is nothing to redraw.
                let _ = cx.update(|_, cx| cx.notify(view));
            })
            .detach();
    }
}

impl Inner {
    /// A drag of `axis`'s thumb, taken hold of `pos` from its start.
    pub fn with_drag_pos(self, axis: Axis, pos: Point<Pixels>) -> Self {
        let mut state = self;
        match axis {
            Axis::Vertical => state.drag_pos.y = pos.y,
            Axis::Horizontal => state.drag_pos.x = pos.x,
        }
        state.dragged_axis = Some(axis);
        state.last_update = Instant::now();
        state.drag_update_scheduled = false;
        state.drag_update_generation = state.drag_update_generation.wrapping_add(1);
        state
    }

    /// The drag ended at `now`; the bar stays for the idle hold after it.
    pub fn with_unset_drag_pos(self, now: Instant) -> Self {
        let mut state = self;
        state.dragged_axis = None;
        state.drag_update_scheduled = false;
        state.drag_update_generation = state.drag_update_generation.wrapping_add(1);
        state.last_scroll_time = Some(now);
        state
    }

    /// The pointer is over `axis`'s bar, or none, as of `now`.
    pub fn with_hovered(self, axis: Option<Axis>, now: Instant) -> Self {
        let mut state = self;
        state.hovered_axis = axis;
        state.last_scroll_time = Some(now);
        state
    }

    /// The pointer is over `axis`'s thumb, or none.
    pub fn with_hovered_on_thumb(self, axis: Option<Axis>) -> Self {
        let mut state = self;
        state.hovered_on_thumb = axis;
        if axis.is_some() && self.is_visible() {
            state.last_scroll_time = Some(Instant::now());
        }
        state
    }

    /// The area moved to `offset` at `time`.
    pub fn with_last_scroll(self, offset: Point<Pixels>, time: Option<Instant>) -> Self {
        let mut state = self;
        state.last_scroll_offset = offset;
        state.last_scroll_time = time;
        state
    }

    /// Whether the bar shows at all, or is being dragged.
    fn is_visible(self) -> bool {
        self.dragged_axis.is_some() || self.visibility.is_showing(Instant::now())
    }
}
