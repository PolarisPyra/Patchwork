//! The computer itself.
//!
//! What kind it is, keeping memory out of dumps and swap, whether it is offline, and Patchwork's
//! icon in its launcher.

pub mod device;
pub mod graphics;
#[cfg(feature = "launcher-icon")]
pub mod launcher;
pub mod memory;
pub mod network;
