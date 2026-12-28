//! Patchwork's plain domain types: chats and messages, agents and providers, the chat apps and
//! import sources, and settings values.
//!
//! Everything here is data and pure functions over it, with no files, processes or windows, so
//! the desktop, the phone and the view crates share one set of types.

pub mod backgrounds;
pub mod capability;
pub mod chats;
pub mod composer;
pub mod device;
pub mod goal;
pub mod handoff;
pub mod import;
pub mod logging;
pub mod permissions;
pub mod platform;
pub mod projects;
pub mod prompt_templates;
pub mod provider;
pub mod secrets;
pub mod terminal;
pub mod themes;
pub mod update_channel;
pub mod workflows;
