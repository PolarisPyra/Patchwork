//! Loom's Android host.
//!
//! The app's Rust side runs on a guest thread: GPUI's app model on [`GuestPlatform`], which opens
//! no window, and a Loom tree held by a [`Surface`]. Each render's changes go to Java as one
//! frame, and Java builds and updates real Android views from it (apps/android/host, Loom.java).
//! What the person does comes back as [`HostEvent`]s, which wake the guest thread.

// Rust guideline compliant 2026-10-09

mod bridge;
mod capabilities;
mod events;
mod frame;
mod guest;
mod perf;
mod svg;
mod surface;

pub use bridge::{call, frame, image, static_string};
#[cfg(target_os = "android")]
pub use bridge::{Assets, start};
#[cfg(target_os = "android")]
pub use jni;
pub use capabilities::{DeviceFeatures, capabilities};
pub use frame::{FrameError, MAGIC, VERSION, decode_frame, encode_frame, replay};
pub use events::{HostEvent, Install, Picture, Speech, is_dark, post, take_events};
pub use guest::{GuestPlatform, on_wake, wake};
pub use perf::FrameTimes;
pub use surface::Surface;
pub use svg::rasterize;
