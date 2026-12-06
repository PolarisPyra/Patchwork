//! Runs agent turns by spawning the agent CLIs and translating their JSONL output into
//! `ChatEvent`s.
//!
//! Each turn is one child process; its stdin stays open while the turn runs so approvals can be
//! answered. `Runner` is the entry point.
//!
//! The code is grouped by feature, one folder each, and each folder's `mod.rs` declares the files
//! it is made of.

// Rust guideline compliant 2026-10-09

pub(crate) mod approvals;
pub(crate) mod capabilities;
pub mod changes;
pub(crate) mod goal;
mod lock;
mod messages;
mod output;
mod tasks;
pub(crate) mod turn;

use approvals::answer::{decide, unasked};
#[doc(inline)]
pub use approvals::answer::ApprovalDecision;
#[doc(inline)]
pub use goal::{Upkeep, is_goal_continuation, is_upkeep, upkeep};
#[doc(inline)]
pub use messages::dispatch::{Dispatched, Route, Target};
#[doc(inline)]
pub use messages::queue::FollowUpInput;
pub(crate) use output::log::{log_command, log_event};
pub(crate) use output::stream::publish;
pub(crate) use turn::instructions::{agent_instructions, system_prompt};
#[doc(inline)]
pub use turn::runner::{Delivery, Runner};
#[doc(inline)]
pub use turn::cli_env::{EnvCheck, Restarted};
#[doc(inline)]
pub use turn::start::TurnRequest;
