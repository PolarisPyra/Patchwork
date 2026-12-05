//! Patchwork's phone screens and what they share: the chat with its turn rail and voice mode, the
//! approvals waiting, the drawer and its lists, settings with the frame-rate HUD, and pairing with
//! its QR scanner. Each screen asks the app to move between screens with an event.

// Rust guideline compliant 2026-10-09

pub mod shared;

pub mod approvals;
pub mod archived;
pub mod chat;
pub mod chats;
pub mod drawer;
pub mod hud;
mod keyboard;
mod overscroll;
pub mod pairing;
pub mod projects;
mod rail;
pub mod scan;
mod search;
pub mod settings;
pub mod sphere;
pub mod voice;

pub use approvals::{ApprovalsEvent, ApprovalsScreen};
pub use archived::{ArchivedEvent, ArchivedScreen};
pub use chat::{ChatEvent, ChatScreen};
pub use chats::{ChatsEvent, ChatsScreen};
pub use drawer::{DrawerEvent, DrawerScreen};
pub use pairing::{PairingEvent, PairingScreen};
pub use projects::{ProjectsEvent, ProjectsScreen};
pub use settings::{SettingsEvent, SettingsScreen};
