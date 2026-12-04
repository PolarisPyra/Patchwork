//! The gateway's settings, and what passes between it and the chat apps.

// Rust guideline compliant 2026-10-09

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use super::platform::Platform;
use crate::core::chats::AccessMode;

/// Which chat apps Patchwork answers on, and what the chats it starts there may do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GatewaySettings {
    pub platforms: HashMap<Platform, PlatformSettings>,
    /// What chats started from a chat app may do without asking.
    pub access: AccessMode,
    /// The project chats started from a chat app open in; none starts them as chats.
    pub project_id: Option<String>,
    /// The personality, from the personalities folder, that chats started from a chat app talk
    /// in; none gives them Patchwork's own.
    pub personality: Option<String>,
}

impl GatewaySettings {
    /// The settings of `platform`, empty when it was never set up.
    #[must_use]
    pub fn platform(&self, platform: Platform) -> PlatformSettings {
        self.platforms.get(&platform).cloned().unwrap_or_default()
    }
}

/// One platform's settings. Its secrets are kept in the system credential store instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlatformSettings {
    pub enabled: bool,
    /// The values of its `Platform::settings` fields, by key.
    pub values: BTreeMap<String, String>,
}

impl PlatformSettings {
    /// The value of the setting `key`, empty when it was never set.
    #[must_use]
    pub fn value(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }
}

/// Where a platform's connection stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    /// Switched on, and waiting for the vault to be unlocked: its password was not entered, or
    /// its key could not be had.
    Locked,
    Connecting,
    /// Connected, as the bot or account named.
    Connected(String),
    Error(String),
}

impl Status {
    /// How a chat app's connection shows beside its agent: online while connected and `in_use`,
    /// away while connected but idle or still connecting, offline otherwise.
    #[must_use]
    pub fn presence(&self, in_use: bool) -> Presence {
        match self {
            Self::Connected(_) if in_use => Presence::Online,
            Self::Connected(_) | Self::Connecting | Self::Locked => Presence::Away,
            Self::Off | Self::Error(_) => Presence::Offline,
        }
    }
}

/// How a chat app shows beside its agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Online,
    Away,
    Offline,
}

/// A pairing: who sent a chat app's bot a pairing code, and may use Patchwork from there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    pub platform: Platform,
    /// Their id on the platform.
    pub id: String,
    pub name: String,
    /// Epoch milliseconds.
    pub paired_at: u64,
    /// The conversation they last wrote from, where a chat can be continued for them.
    #[serde(default, rename = "chat", skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
}

/// Something a chat app had Patchwork do, for the list in Settings. What it was given stays out:
/// that holds prompts and settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAppCall {
    /// Epoch milliseconds.
    pub at: u64,
    /// The chat app it came from, when the conversation is still bound.
    pub platform: Option<Platform>,
    /// The pairings in that conversation, by name.
    pub who: String,
    pub capability: String,
    /// What the capability may do: `read`, `act`, `change` or `confirm`.
    pub permission: String,
    pub ok: bool,
}

/// A conversation on a chat app and the chat it talks to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub platform: Platform,
    #[serde(rename = "chat")]
    pub conversation: String,
    pub chat_id: String,
}

/// Where a chat stands with the chat apps, for the task list and the chat's menu.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatApps {
    /// The conversations on it now: those that talk to it, and those whose agent works with it.
    pub conversations: Vec<Binding>,
    /// When one of them last asked for a reply or got one, in epoch milliseconds.
    pub used_at: Option<u64>,
}

impl ChatApps {
    /// How long after its last use a conversation still counts as in use, in milliseconds.
    const IN_USE_MS: u64 = 10 * 60 * 1000;

    /// Whether one of the conversations was used lately, as of `now` in epoch milliseconds.
    #[must_use]
    pub fn in_use(&self, now: u64) -> bool {
        self.used_at
            .is_some_and(|at| now.saturating_sub(at) < Self::IN_USE_MS)
    }
}

/// A conversation on a chat app that notices go to: a pairing's latest one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatPlace {
    pub platform: Platform,
    pub conversation: String,
    /// The pairing's name.
    pub name: String,
}

/// Where a new chat opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// Outside any project.
    Conversation,
    /// In the project with this id.
    Project(String),
}
