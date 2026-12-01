//! Patchwork's Android client: a GPUI app that connects to a running Patchwork.

// Rust guideline compliant 2026-10-09

#[cfg(target_os = "android")]
mod app;
mod back_swipe;
#[cfg(target_os = "android")]
mod camera;
mod fps;
mod nav;
pub mod saved;
#[cfg(target_os = "android")]
mod voice;

pub use nav::Nav;

#[cfg(target_os = "android")]
pub use app::android_main;
