//! Wire constants and re-exported capability types for compatibility and feature gating between
//! Patchwork peers.

// Rust guideline compliant 2026-10-09

pub use patchwork_model::capability::{Capabilities, CapabilityVersion, Compatibility, Features};

/// The HTTP header carrying a client's current [`CapabilityVersion`].
pub const CAP_HEADER: &str = "x-patchwork-cap";
/// The HTTP header carrying a client's minimum accepted [`CapabilityVersion`].
pub const MIN_CAP_HEADER: &str = "x-patchwork-min-cap";
/// The HTTP header carrying a client's [`Features`] bitmask.
pub const FEATURES_HEADER: &str = "x-patchwork-features";
/// The query parameter carrying a client's current [`CapabilityVersion`] on WebSocket upgrades.
pub const CAP_PARAM: &str = "cap";
/// The query parameter carrying a client's minimum accepted [`CapabilityVersion`] on WebSocket
/// upgrades.
pub const MIN_CAP_PARAM: &str = "minCap";
/// The query parameter carrying a client's [`Features`] bitmask on WebSocket upgrades.
pub const FEATURES_PARAM: &str = "features";
