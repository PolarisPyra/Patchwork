//! The client state every app reads, desktop and phone: how the connection stands, the projects,
//! the chats, the open chat's messages, the approvals waiting, and the paired devices. Each store
//! keeps its own part current
//! from what a [`crate::RemoteTransport`] answers and pushes.

mod agents;
mod approvals;
mod chats;
mod connection;
mod devices;
mod handoffs;
mod messages;
mod projects;
mod usage;

pub use agents::AgentsStore;
pub use approvals::{ApprovalsStore, PendingApproval};
pub use chats::{ChatsStore, Draft};
pub use connection::{ConnectionState, Pairing};
pub(crate) use connection::{AppActivity, NetworkState};
pub use devices::DevicesStore;
pub use handoffs::{HandoffState, HandoffsStore};
pub use messages::{HistoryMeta, MessagesStore};
pub use projects::RemoteProjectsStore;
pub use usage::UsageStore;
