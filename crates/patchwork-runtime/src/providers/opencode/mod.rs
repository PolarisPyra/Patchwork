//! OpenCode CLI discovery, version/database detection, diagnostics, and 2.x server bridge.

pub mod bridge;
pub mod cli;
pub mod env;
mod config;
mod server;

#[doc(inline)]
pub use config::{
    SHARED_DATABASE, V1_DATABASE, auth, catalog, data_dir, major_version, models,
    needs_own_database, opencode_bin,
};
