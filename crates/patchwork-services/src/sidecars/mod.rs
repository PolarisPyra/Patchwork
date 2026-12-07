//! The machines beside Patchwork's core, each driven from its own module: the integrated
//! terminal's shells ([`terminal`]).
//!
//! None of them knows the core.

pub mod terminal;

use crate::platform as system;
pub use crate::platform::Error;
