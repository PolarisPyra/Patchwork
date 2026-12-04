//! The app: the activity it starts from, its screens, the phone's parts it reaches, the frame-rate
//! HUD and what it saves between launches.

// Rust guideline compliant 2026-10-09

#[cfg(target_os = "android")]
mod activity;
pub(crate) mod device;
pub(crate) mod fps;
pub(crate) mod nav;
pub mod storage;

#[cfg(target_os = "android")]
pub use activity::android_main;
