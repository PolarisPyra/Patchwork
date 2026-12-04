//! What the platform says about the finger, with stand-ins off Android for the tests.

// Rust guideline compliant 2026-10-09

#[cfg(not(target_os = "android"))]
use gpui::TouchPhase;
use gpui::{Pixels, Point, ScrollEvent};
use std::time::Instant;

/// Where the finger of a touch `event` is, `None` once it has let go. Android says where the
/// finger really is, which a pan locked to one way does not.
#[cfg(target_os = "android")]
pub(super) fn finger(_event: &ScrollEvent, _trail: Point<Pixels>) -> Option<Point<Pixels>> {
    patchwork_android_platform::finger()
}

/// Where the finger of a touch `event` is, off Android: the pan's `trail`, until it ends.
#[cfg(not(target_os = "android"))]
pub(super) fn finger(event: &ScrollEvent, trail: Point<Pixels>) -> Option<Point<Pixels>> {
    let ended = matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
    (!ended).then_some(trail)
}

#[cfg(target_os = "android")]
pub(super) fn finger_samples() -> Vec<(Instant, (f32, f32))> {
    patchwork_android_platform::take_finger_samples()
        .into_iter()
        .map(|(at, p)| (at, (f32::from(p.x), f32::from(p.y))))
        .collect()
}

#[cfg(not(target_os = "android"))]
pub(super) fn finger_samples() -> Vec<(Instant, (f32, f32))> {
    Vec::new()
}

#[cfg(target_os = "android")]
pub(super) fn touch_slop() -> f32 {
    patchwork_android_platform::touch_slop()
}

#[cfg(not(target_os = "android"))]
pub(super) fn touch_slop() -> f32 {
    12.
}

#[cfg(target_os = "android")]
pub(super) fn clear_gesture_exclusion() {
    patchwork_android_platform::set_gesture_exclusion(None);
}

#[cfg(not(target_os = "android"))]
pub(super) fn clear_gesture_exclusion() {}
