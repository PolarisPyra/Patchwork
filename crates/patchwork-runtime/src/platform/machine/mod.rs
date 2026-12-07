//! The computer itself.
//!
//! What kind it is, keeping memory out of dumps and swap, and Patchwork's icon in its launcher.

pub mod device;
#[cfg(feature = "launcher-icon")]
pub mod launcher;
pub mod memory;
