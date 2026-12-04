//! The user's messages: sending one, and those sent while a turn runs, steered into it or queued
//! behind it.

// Rust guideline compliant 2026-10-09

mod between;
pub(in crate::core::orchestration) mod dispatch;
pub(in crate::core::orchestration) mod queue;
pub(in crate::core::orchestration) mod send;
