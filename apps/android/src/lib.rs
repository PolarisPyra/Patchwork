//! Patchwork's Android client: a GPUI app that connects to a running Patchwork.

// Rust guideline compliant 2026-10-09

mod app;

pub use app::nav::Nav;
pub use app::storage::pairing as saved;

#[cfg(target_os = "android")]
pub use app::android_main;
