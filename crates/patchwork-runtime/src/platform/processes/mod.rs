//! Programs Patchwork runs and the ones already running.
//!
//! The command and environment they start with, the user's shells, the range and systemd scope a
//! command runs in, the process table, the job objects that tie programs to Patchwork on
//! Windows, and the one Patchwork per data folder.

pub mod contained;
pub mod environment;
pub mod instance;
pub mod programs;
pub mod running;
pub mod scope;
pub mod shells;
pub mod tied;
#[cfg(windows)]
mod win32;
