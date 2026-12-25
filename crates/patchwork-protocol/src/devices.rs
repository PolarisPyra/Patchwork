//! Pairing and paired devices, and the event log, which the server answers itself.

use serde::{Deserialize, Serialize};

use crate::capability::Capabilities;
use crate::frames::PushFrame;

pub use patchwork_domain::device::DeviceAbout;

/// A paired device, as the web client's `Device` type has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    /// What it runs, such as `ios`, `android` or `web`.
    pub platform: String,
    /// What its token may do: `read`, `write`, `terminal`, `admin`.
    #[serde(default)]
    pub scopes: Vec<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub last_seen_at: Option<i64>,
    /// The token's first few characters.
    #[serde(default)]
    pub token_hint: String,
    /// Its model, system and Patchwork version, as it last said; empty from an older app.
    #[serde(default)]
    pub about: DeviceAbout,
    /// Its last advertised wire capabilities and feature bitmask; None if never reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
    /// Display name of the network this device paired over, such as `Tailscale` or `Ethernet`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    /// Normalized base URL this device paired over, such as `http://100.127.127.68:7703`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_url: Option<String>,
}

/// The params of `auth.devices.revoke`: the device to unpair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceParams {
    pub id: String,
}

/// The answer to `auth.pair.start`: a code a device can claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    pub code: String,
    pub expires_at: i64,
    pub scopes: Vec<String>,
}

/// The answer to `auth.pair.claim`: the device's token, shown once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claimed {
    pub token: String,
    pub device: Device,
}

/// The answer to `pairing.info`: where devices reach the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingInfo {
    pub urls: Vec<String>,
    /// The app's own token for an admin, else empty.
    pub token: String,
    /// Whether devices on the network can reach the app.
    pub reachable: bool,
}

/// The answer to `events.since`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventsSince {
    /// The oldest push that could be replayed.
    pub floor: u64,
    /// The sequence number of the next push.
    pub next: u64,
    /// Pushes to replay; the app keeps none, so a client that missed any reloads.
    pub events: Vec<PushFrame>,
}
