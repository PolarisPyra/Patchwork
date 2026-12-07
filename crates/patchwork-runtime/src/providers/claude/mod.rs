//! Claude Code CLI discovery, settings, auth probe, feature gates, and model catalog.

pub mod cli;
pub mod env;
mod config;

#[doc(inline)]
pub use config::{
    auth, configured_model, credentials, entrypoint, home, mcp_signed_in, models, refresh_sign_in,
    settings_file,
};
