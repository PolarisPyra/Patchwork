//! Settings → Providers: the agent CLIs, whether each is installed
//! and connected, the API providers saved, the presets to add one from, and the model servers on
//! this computer. A CLI's Details and a provider's editor take the whole pane while open.

// Rust guideline compliant 2026-10-09

mod accounts;
mod desktop;
mod auth;
mod cli;
mod env;
mod form;
mod local;
mod pickers;
mod prompt;
mod layout;
mod rows;
mod catalog;

use auth::AntigravityAuth;
use catalog::PromptOf;
pub use catalog::ProvidersState;
pub use layout::render;
