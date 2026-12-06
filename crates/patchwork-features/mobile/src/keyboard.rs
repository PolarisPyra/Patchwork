//! Keeps the transcript steady while the on-screen keyboard moves, and lets a downward drag on
//! the transcript put the keyboard away.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, DispatchPhase, HitboxBehavior, IntoElement, ListState, ScrollEvent, ScrollSource,
    Styled as _, TouchPhase, Window, canvas, px,
};

/// How far, in pixels, a frame's downward drag must move before it puts the keyboard away.
const DISMISS_MIN_DY: f32 = 1.;

/// How far the list must scroll toward its end so the row above the composer stays put.
///
/// `previous` is the bottom inset at the last frame and `bottom` the one now. A list that
/// follows its newest row is already pinned to the bottom and needs no shift.
pub(crate) fn anchor_shift(previous: Option<f32>, bottom: f32, following: bool) -> f32 {
    match previous {
        Some(previous) if !following && previous.is_finite() && bottom.is_finite() => {
            bottom - previous
        }
        _ => 0.,
    }
}

pub(crate) fn fit_shift(shift: f32, room: f32, owed: f32) -> (f32, f32) {
    if shift > 0. {
        let applied = shift.min(room).max(0.);
        (applied, owed + shift - applied)
    } else {
        let forgiven = owed.min(-shift).max(0.);
        (shift + forgiven, owed - forgiven)
    }
}

/// Whether a touch scroll moving `dy` across and `dx` down puts the keyboard away.
///
/// Only a mostly vertical drag toward older messages counts, and only once per gesture while
/// the keyboard is up.
pub(crate) fn drag_dismisses(
    phase: TouchPhase,
    dx: f32,
    dy: f32,
    keyboard_up: bool,
    dismissed: bool,
) -> bool {
    phase == TouchPhase::Moved
        && keyboard_up
        && !dismissed
        && dy >= DISMISS_MIN_DY
        && dy >= dx.abs()
}

/// The keyboard's last bottom inset, and whether the current drag has put it away.
#[derive(Debug, Default)]
pub(crate) struct KeyboardFollow {
    bottom: Cell<Option<f32>>,
    owed: Cell<f32>,
    dismissed: Rc<Cell<bool>>,
}

impl KeyboardFollow {
    /// Shifts `list` by the change in the window's bottom inset since the last frame.
    pub(crate) fn hold_anchor(&self, list: &ListState, window: &Window) {
        let bottom = f32::from(window.insets().effective().bottom);
        self.hold_anchor_at(list, bottom);
    }

    /// Shifts `list` by the change from the last bottom inset to `bottom`.
    pub(crate) fn hold_anchor_at(&self, list: &ListState, bottom: f32) {
        let following = list.is_following_tail();
        let shift = anchor_shift(self.bottom.replace(Some(bottom)), bottom, following);
        if following {
            self.owed.set(0.);
            return;
        }
        let room =
            f32::from(list.max_offset_for_scrollbar().y + list.scroll_px_offset_for_scrollbar().y)
                + shift;
        let (applied, owed) = fit_shift(shift, room, self.owed.get());
        self.owed.set(owed);
        if applied != 0. {
            list.scroll_by(px(applied));
        }
    }

    /// A layer over the transcript that puts the keyboard away when a drag pulls the rows down.
    pub(crate) fn listener(&self) -> AnyElement {
        let dismissed = Rc::clone(&self.dismissed);
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let dismissed = Rc::clone(&dismissed);
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, _| {
                    if phase != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    if event.touch_phase == TouchPhase::Started {
                        let inside = bounds.contains(&event.position)
                            && hitbox.is_hovered_at(event.position, window);
                        dismissed.set(!inside);
                        return;
                    }
                    let delta = event.delta.pixel_delta(px(1.));
                    let keyboard_up = window.insets().ime.bottom > px(0.);
                    if drag_dismisses(
                        event.touch_phase,
                        f32::from(delta.x),
                        f32::from(delta.y),
                        keyboard_up,
                        dismissed.get(),
                    ) {
                        dismissed.set(true);
                        window.dismiss_virtual_keyboard();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}
