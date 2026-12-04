//! Work an agent starts beside its reply: background tasks, subagents, and the commands
//! Patchwork's own agent runs, which can move to the background as jobs.

// Rust guideline compliant 2026-11-23

pub(in crate::core::orchestration) mod background;
pub(in crate::core::orchestration) mod chats;
pub(in crate::core::orchestration) mod delegate;
pub(in crate::core::orchestration) mod dispatch;
pub(in crate::core::orchestration) mod jobs;
pub(in crate::core::orchestration) mod subagents;
pub(in crate::core::orchestration) mod wait;
