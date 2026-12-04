//! API providers as an agent: a turn runs Patchwork's own harness (`crate::core::harness`) against the
//! provider of the task's model, and this maps the harness's `api.*` lines.
//!
//! Store, vault-backed secrets, local discovery, and model listing live in
//! `crate::providers::api`.

// Rust guideline compliant 2026-11-23

mod agent;
pub(crate) use agent::Api;
mod turn;

#[doc(inline)]
pub use crate::providers::api::{
    ApiModel, ApiProvider, DiscoveredServer, Header, KeyChange, KeyStore, ModelsQuery,
    ProviderHealth, ProviderView, default_model, discover, fetch_models, init, key, list, models,
    move_to, probe, provider, providers, remove, resolve, save, servers, sessions_dir,
};
pub use crate::providers::api::{delete_secret, read_secret, store_secret};
pub(crate) use crate::providers::api::{connection, forget_secrets, old_copies, remove_old_copies};
#[doc(inline)]
pub use turn::{
    approval_reply, auth, bridge_request, compact_window_line, interrupt, mcp_reply, parse,
    steer_line, turn_args,
};
