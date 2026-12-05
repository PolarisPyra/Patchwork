//! The operations screens call, one file per feature, each an `impl` block on [`Session`].
//!
//! [`Session`]: crate::Session

// Rust guideline compliant 2026-10-09

mod agents;
mod approvals;
mod cache;
mod chats;
mod desktop_update;
mod devices;
mod messages;
mod projects;
mod server;
mod turns;
mod usage;
