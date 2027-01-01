//! Codex CLI discovery, settings, auth probe, feature flags, and model catalog.

pub mod account;
pub mod cli;
pub mod env;
mod config;

#[doc(inline)]
pub use account::CodexLogin;
#[doc(inline)]
pub use config::{auth, config_file, configured_model, home, models, rollout_files};
