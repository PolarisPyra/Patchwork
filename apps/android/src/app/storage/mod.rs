//! What the app saves in its own data folder between launches.

// Rust guideline compliant 2026-10-09

pub mod pairing;
#[cfg(target_os = "android")]
pub(crate) mod persist;
