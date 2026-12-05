//! A long press on a list row, which opens the row's menu beside it.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::{
    App, Bounds, HitboxBehavior, IntoElement, LongPressEvent, Pixels, Styled as _, TouchPhase,
    Window, canvas,
};

/// Something a tap or a menu choice does.
pub type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a long press does, given where on the screen the held row is.
pub type Hold = Rc<dyn Fn(Bounds<Pixels>, &mut Window, &mut App)>;

/// A layer over a row that runs `run` with the row's bounds when a finger rests on the row,
/// with a tap of the vibration motor.
///
/// It claims the press, so no tap follows when the finger lifts. The layer takes no taps or pans
/// of its own; they reach the row under it as before.
pub fn on_hold(run: Hold) -> impl IntoElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            let run = Rc::clone(&run);
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if !phase.bubble()
                    || event.phase != TouchPhase::Started
                    || window.default_prevented()
                    || !hitbox.is_hovered(window)
                {
                    return;
                }
                window.prevent_default();
                crate::shared::haptic(crate::shared::Haptic::LongPress, cx);
                run(hitbox.bounds, window, cx);
            });
        },
    )
    .absolute()
    .inset_0()
}
