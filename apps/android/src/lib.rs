//! Patchwork's Android client.
//!
//! Java builds the screen out of Android views; this crate runs on Loom's guest thread, keeps
//! GPUI's app model for the session with a running Patchwork, and describes each screen as a Loom
//! tree that Java brings its views in line with.

// Rust guideline compliant 2026-10-09

mod device;
mod screens;
mod shell;
mod start;
pub mod storage;
mod ui;

pub use shell::Shell;
pub use start::run;
pub use storage::pairing as saved;
