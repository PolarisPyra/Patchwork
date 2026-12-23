//! A tooltip that shows below its control after the pointer rests on it.
//!
//! The control keeps a [`TooltipState`], tells it when the pointer enters or leaves and where it
//! was laid out, and draws [`TooltipState::overlay`] among its children.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, Bounds, ElementId, Entity, Pixels, Task, Window, anchored, deferred, div,
    point, prelude::*, px,
};

/// How long the pointer rests on a control before its tooltip shows.
pub const TOOLTIP_DELAY: Duration = Duration::from_millis(500);
/// The space between a control and the tooltip below it.
const GAP: f32 = 4.;
/// The least room a tooltip keeps from the window's edges.
const EDGE: f32 = 8.;

/// Draws a tooltip's contents.
pub type TooltipContent = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// Whether one control's tooltip is showing, and where the control is.
#[derive(Debug, Default)]
pub struct TooltipState {
    shown: bool,
    pending: Option<Task<()>>,
    bounds: Option<Bounds<Pixels>>,
}

impl TooltipState {
    /// The state of the tooltip of the control `id`, kept while the control is drawn.
    pub fn of(id: &ElementId, window: &mut Window, cx: &mut App) -> Entity<Self> {
        window.use_keyed_state(
            ElementId::NamedChild(std::sync::Arc::new(id.clone()), "tooltip".into()),
            cx,
            |_, _| Self::default(),
        )
    }

    /// Whether the tooltip is showing.
    #[must_use]
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// Whether the tooltip shows or is about to, and so needs to know where the control is.
    #[must_use]
    pub fn needs_place(&self) -> bool {
        self.shown || self.pending.is_some()
    }

    /// Notes that the pointer entered or left the control: entering shows the tooltip after
    /// [`TOOLTIP_DELAY`], leaving hides it.
    pub fn hover(state: &Entity<Self>, hovered: bool, cx: &mut App) {
        if hovered {
            let weak = state.downgrade();
            let task = cx.spawn(async move |cx| {
                cx.background_executor().timer(TOOLTIP_DELAY).await;
                let _ = weak.update(cx, |state, cx| {
                    state.shown = true;
                    state.pending = None;
                    cx.notify();
                });
            });
            state.update(cx, |state, cx| {
                state.pending = Some(task);
                // Drawn again so that the control says where it is before the tooltip shows.
                cx.notify();
            });
        } else {
            Self::hide(state, cx);
        }
    }

    /// Hides the tooltip, and cancels one about to show, as a press on the control does.
    pub fn hide(state: &Entity<Self>, cx: &mut App) {
        state.update(cx, |state, cx| {
            state.pending = None;
            if state.shown {
                state.shown = false;
                cx.notify();
            }
        });
    }

    /// Notes where the control was laid out, for the tooltip to sit below it.
    pub fn place(state: &Entity<Self>, bounds: Bounds<Pixels>, cx: &mut App) {
        state.update(cx, |state, _| state.bounds = Some(bounds));
    }

    /// The tooltip, centered below the control, while it shows.
    #[must_use]
    pub fn overlay(
        state: &Entity<Self>,
        content: &TooltipContent,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let this = state.read(cx);
        let bounds = this.bounds.filter(|_| this.shown)?;
        Some(
            deferred(
                anchored()
                    .position(point(bounds.left(), bounds.bottom() + px(GAP)))
                    .snap_to_window_with_margin(px(EDGE))
                    .child(
                        // As wide as the control, so a narrower or wider tooltip centers on it.
                        div()
                            .w(bounds.size.width)
                            .flex()
                            .justify_center()
                            .child(content(window, cx)),
                    ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
