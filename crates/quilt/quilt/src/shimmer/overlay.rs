//! Draws every highlight in a window from one small view, over the views the text is in.
//!
//! An animation redraws the view it is in on each frame. A working label is a few words in a
//! sidebar or a long chat, and redrawing all of that at the display's rate is most of what an app
//! with agents at work would do. Here the text is drawn once with its view, which then stays
//! cached, and only the overlay is drawn again as the highlight moves.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ContentMask, Context, Element, ElementId, Global, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Position, Render, Style, Window, WindowId,
    px, relative,
};

use super::Lit;

/// The view that draws the highlight of each [`ShimmerText`](super::ShimmerText) set
/// [`on_overlay`](super::ShimmerText::on_overlay).
///
/// Add it, uncached, to the window's root view after what holds the text and before whatever is
/// drawn over that, such as dialogs. It fills its parent and takes no clicks. Something drawn over
/// the text by the text's own view needs a [`ShimmerCover`].
pub struct ShimmerOverlay {
    slots: Rc<Slots>,
    /// What every sweep is timed from, so all of them move together.
    epoch: Instant,
}

/// What is on screen for an overlay to draw.
///
/// The element state of each text and cover owns its slot, and GPUI keeps that for exactly as long
/// as the element is on screen, also while its view is drawn from cache. A slot outlives its
/// element by the one frame in which the element goes.
#[derive(Default)]
struct Slots(RefCell<Vec<Weak<RefCell<Slot>>>>);

/// The slots of each window that has an overlay.
#[derive(Default)]
struct Overlays(HashMap<WindowId, Weak<Slots>>);

impl Global for Overlays {}

/// Something the overlay draws, or draws around.
pub(super) enum Slot {
    Text {
        lit: Lit,
        duration: Duration,
        mask: ContentMask<Pixels>,
    },
    Cover(Bounds<Pixels>),
}

impl Slot {
    /// A slot for `lit`, seen through the mask it is being painted in.
    pub(super) fn text(lit: Lit, duration: Duration, window: &Window) -> Self {
        Self::Text {
            lit,
            duration,
            mask: window.content_mask(),
        }
    }
}

impl ShimmerOverlay {
    /// The overlay of `window`, which its texts use from now on.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let slots = Rc::new(Slots::default());
        let overlays = &mut cx.default_global::<Overlays>().0;
        overlays.retain(|_, slots| slots.strong_count() > 0);
        overlays.insert(window.window_handle().window_id(), Rc::downgrade(&slots));
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                cx.notify();
            }
        })
        .detach();
        Self {
            slots,
            epoch: cx.background_executor().now(),
        }
    }

    /// Whether `window` has an overlay.
    pub(super) fn is_in(window: &Window, cx: &App) -> bool {
        Self::slots(window, cx).is_some()
    }

    fn slots(window: &Window, cx: &App) -> Option<Rc<Slots>> {
        cx.try_global::<Overlays>()?
            .0
            .get(&window.window_handle().window_id())?
            .upgrade()
    }

    /// Hands `slot` to the window's overlay for as long as the element `id` stays on screen.
    pub(super) fn show(id: &GlobalElementId, slot: Slot, window: &mut Window, cx: &App) {
        let Some(slots) = Self::slots(window, cx) else {
            return;
        };
        window.with_element_state(id, |held: Option<Rc<RefCell<Slot>>>, _| {
            let held = if let Some(held) = held {
                held.replace(slot);
                held
            } else {
                let held = Rc::new(RefCell::new(slot));
                slots.0.borrow_mut().push(Rc::downgrade(&held));
                held
            };
            ((), held)
        });
    }
}

impl fmt::Debug for ShimmerOverlay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShimmerOverlay")
            .field("slots", &self.slots.0.borrow().len())
            .finish_non_exhaustive()
    }
}

impl Render for ShimmerOverlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Highlights {
            slots: Rc::clone(&self.slots),
            epoch: self.epoch,
        }
    }
}

/// Paints the highlights of an overlay's slots, and asks for the next frame while there are any.
struct Highlights {
    slots: Rc<Slots>,
    epoch: Instant,
}

impl Element for Highlights {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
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
    ) -> (LayoutId, ()) {
        (window.request_layout(filling(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut live = Vec::new();
        self.slots.0.borrow_mut().retain(|slot| {
            let slot = slot.upgrade();
            let on_screen = slot.is_some();
            live.extend(slot);
            on_screen
        });
        let covers: Vec<_> = live
            .iter()
            .filter_map(|slot| match &*slot.borrow() {
                Slot::Cover(bounds) => Some(*bounds),
                Slot::Text { .. } => None,
            })
            .collect();
        let elapsed = cx.background_executor().now() - self.epoch;
        let mut moving = false;
        for slot in &live {
            let Slot::Text {
                lit,
                duration,
                mask,
            } = &*slot.borrow()
            else {
                continue;
            };
            // Scrolled out of its view, but still drawn by it.
            if !mask.bounds.intersects(&lit.bounds) {
                continue;
            }
            moving = true;
            window.with_content_mask(Some(*mask), |window| {
                lit.paint(phase(elapsed, *duration), &covers, window, cx);
            });
        }
        if moving && window.is_window_active() {
            window.request_animation_frame();
        }
    }
}

/// How far into a sweep of `duration` the clock is, from 0 to 1.
fn phase(elapsed: Duration, duration: Duration) -> f32 {
    let into = elapsed.as_nanos() % duration.as_nanos().max(1);
    // Reduced first: an f32 of the whole uptime would not hold a fraction of a second.
    Duration::from_nanos(u64::try_from(into).unwrap_or(0)).div_duration_f32(duration)
}

/// The layout of an element that fills its parent without taking room in it.
fn filling() -> Style {
    let mut style = Style {
        position: Position::Absolute,
        ..Style::default()
    };
    style.inset.top = px(0.).into();
    style.inset.left = px(0.).into();
    style.size.width = relative(1.).into();
    style.size.height = relative(1.).into();
    style
}

/// Keeps highlights off whatever this is a child of, and over the same area.
///
/// For what a view draws on top of its own shimmering text, such as a button that floats over a
/// list, which the overlay would otherwise draw across.
pub struct ShimmerCover {
    id: ElementId,
}

impl ShimmerCover {
    /// A cover, with an `id` unique within its parent.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into() }
    }
}

impl fmt::Debug for ShimmerCover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShimmerCover")
            .field("id", &self.id)
            .finish()
    }
}

impl Element for ShimmerCover {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
    ) -> (LayoutId, ()) {
        (window.request_layout(filling(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(id) = id {
            ShimmerOverlay::show(id, Slot::Cover(bounds), window, cx);
        }
    }
}
