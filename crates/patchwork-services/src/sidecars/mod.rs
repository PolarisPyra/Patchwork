//! The machines beside Patchwork's core, each driven from its own module: the integrated
//! terminal's shells ([`terminal`]), and the computer's screen, pointer and keyboard
//! ([`computer`]).
//!
//! None of them knows the core.

// Rust guideline compliant 2026-10-09

pub mod computer;
pub mod terminal;

use crate::platform as system;
pub use crate::platform::Error;
