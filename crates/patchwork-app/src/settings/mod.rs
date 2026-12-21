//! Settings: the dialog around the panes, its sections, its title, and which pane is open.
//!
//! Each pane draws itself in its own file or folder here, and the
//! controls they share are in [`controls`]. A change is saved at once and handed to the workspace
//! with [`SettingsEvent::Changed`].

mod controls;
mod dialog;
mod history;
mod keyboard;
mod nav;
pub(crate) mod nav_motion;
mod pages;
mod chat;
#[cfg(feature = "voice")]
mod voice;
mod costs;
mod devices;
mod extensions;
mod gateway;
mod general;
mod logs;
mod mcp;
mod models;
mod notifications;
mod permissions;
mod projects;
mod providers;
mod scheduled;
mod security;
mod shortcuts;
mod sigils;
mod ssh;
mod terminal;
mod themes;
mod tokens;
mod updates;
mod worktrees;
mod layout;

pub(crate) use nav::{Hit, destinations};
pub use dialog::{SettingsDialog, SettingsEvent};
pub use general::show_app_icon;
pub use permissions::{kind_label, scope_name};
pub use shortcuts::{bind_keys, command_action, key_label, page_commands};
