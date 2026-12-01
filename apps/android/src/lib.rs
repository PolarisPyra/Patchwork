//! Patchwork's Android client: a GPUI app that connects to a running Patchwork.

// Rust guideline compliant 2026-10-09

#[cfg_attr(
    not(any(target_os = "android", test)),
    expect(
        dead_code,
        reason = "only the Android app and the tests ask what the phone is"
    )
)]
mod about;
mod animation;
#[cfg(target_os = "android")]
mod app;
#[cfg(target_os = "android")]
mod camera;
mod fps;
mod gesture;
mod nav;
pub mod saved;
#[cfg(target_os = "android")]
mod voice;

pub use nav::Nav;

#[cfg(target_os = "android")]
pub use app::android_main;
