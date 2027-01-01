//! Subscription usage limits (session / weekly windows) per agent and per account.
//!
//! Every number here is one a provider reported through its own interface or event stream; none
//! is estimated. Reads are cached and throttled, and a rate-limited read backs off while the
//! last good numbers stay visible.

mod types;

#[doc(inline)]
pub use types::{ProviderUsage, UsageWindow};

pub mod claude;
pub(crate) mod codex;
mod antigravity;
mod kimi;
mod opencode;

mod cache;

use cache::window_label;
#[doc(inline)]
pub use cache::UsageCache;
