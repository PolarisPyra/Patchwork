//! OpenAI-compatible API providers: catalog store, vault-backed secrets, local server discovery,
//! health checks, and model listing.

mod health;
mod models;
mod secrets;
pub mod servers;
mod store;

#[doc(inline)]
pub use patchwork_domain::provider::api::{
    ApiModel, ApiProvider, Header, KeyChange, KeyStore, ProviderView,
};
#[doc(inline)]
pub use health::{DiscoveredServer, ProviderHealth, discover, probe};
#[doc(inline)]
pub use crate::harness::error_text;
#[doc(inline)]
pub use models::{
    ModelsQuery, connection, default_model, fetch_models, is_deepseek, models,
    remember_context_window, resolve,
};
#[doc(inline)]
pub use secrets::{
    delete_secret, forget_secrets, key, old_copies, read_secret, remove_old_copies, store_secret,
};
#[doc(inline)]
pub use store::{init, list, move_provider, move_to, provider, providers, remove, save, sessions_dir};
