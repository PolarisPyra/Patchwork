//! Reads an agent's output for one turn and hands each event to the modules that handle it.

// Rust guideline compliant 2026-10-09

mod approvals;
mod calls;
mod compaction;
mod dispatch;
mod exit;
mod idle;
mod read;
mod unprompted;

pub(in crate::core::orchestration) use read::ingest;
pub(in crate::core::orchestration) use unprompted::Wake;
