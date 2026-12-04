//! Patchwork's phone chat screens: one chat, with its turn rail and voice mode, and the approvals
//! waiting. Each asks the app to move between screens with an event.

pub mod approvals;
pub mod chat;
mod keyboard;
mod overscroll;
mod rail;
pub mod sphere;
pub mod voice;

pub use approvals::{ApprovalsEvent, ApprovalsScreen};
pub use chat::{ChatEvent, ChatScreen};
