//! The files a reply changed: which changes were its own, and the snapshots of the project taken
//! around each turn.

pub(in crate::core::orchestration) mod attribution;
pub mod checkpoint;
pub mod turn_files;
