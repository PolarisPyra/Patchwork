//! Native Android platform support for GPUI.
//!
//! GPUI ships no Android backend, so Patchwork has its own. It connects GPUI to a
//! `NativeActivity` through `android-activity`. The app's `android_main` hands its
//! [`AndroidApp`](android_activity::AndroidApp) to [`init`] and passes an [`AndroidPlatform`] to
//! `Application::with_platform`. Rendering goes through `gpui_wgpu` on Vulkan, and text through
//! `cosmic-text`.

// Rust guideline compliant 2026-10-09

#[cfg(target_os = "android")]
mod android;

mod capabilities;

#[cfg(any(target_os = "android", test))]
mod centroid;

#[cfg(any(target_os = "android", test))]
mod edit;

#[cfg(any(target_os = "android", test))]
#[cfg_attr(
    not(target_os = "android"),
    expect(
        dead_code,
        reason = "only the Android window calls some of it; host builds run its tests"
    )
)]
mod fling;

#[cfg(target_os = "android")]
pub use android::{
    AndroidPlatform, DeviceEvent, Install, Patchwork_onCreate, Speech, absorb_fling,
    animation_scales, finger, haptic, init, install_update, keyboard_hiding, on_device_event,
    pick_files, presented, refresh_rate, set_back_enabled, set_gesture_exclusion, speech_cancel,
    speech_start, speech_stop, take_finger_samples, touch_slop,
};

#[cfg(target_os = "android")]
pub use android_activity;

pub use capabilities::{DeviceFeatures, capabilities};
