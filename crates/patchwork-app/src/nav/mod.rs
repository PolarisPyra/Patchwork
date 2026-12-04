//! Where the window is: the page that fills it, the sidebar's view, and the places back and
//! forward return to.
//!
//! `history.rs` keeps back and forward and the place saved for the next launch; `open.rs` opens a
//! chat or an agent's page in this window.

// Rust guideline compliant 2026-10-09

mod history;
mod open;

pub use patchwork_desktop_sidebar::View;

/// Somewhere the back and forward buttons return to.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Place {
    Orchestrator,
    /// A chat, by its id.
    Chat(String),
    /// A chat opened from an orchestrator card: read-only, with the sidebar closed.
    Peek(String),
    /// An agent's page, by the agent's id.
    Agent(String),
}

/// What fills the window beside the activity bar.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The sidebar, the open chat, and the panels around it.
    Chats,
    Orchestrator,
}
