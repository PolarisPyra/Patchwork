//! Claude Code CLI discovery, settings, auth probe, feature gates, and model catalog.

pub mod cli;
pub mod env;
mod config;

#[doc(inline)]
pub use config::{
    ClaudeAuthStatus, ClaudeIdentity, auth, auth_status, auth_status_probe, configured_model,
    credentials, entrypoint, home, home_in, identity, mcp_signed_in, models, refresh_sign_in,
    settings_file, settings_file_in, sign_out,
};
