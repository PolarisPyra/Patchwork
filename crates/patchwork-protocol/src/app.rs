//! What the app tells clients about itself: version, settings, agents and projects.

// Rust guideline compliant 2026-10-09

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::capability::{Capabilities, CapabilityVersion, Features};
use crate::chats::{AccessMode, wire_access_mode};

/// The answer to `server.info`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub version: String,
    /// The operating system as Node names it: `linux`, `darwin` or `win32`.
    pub platform: String,
    #[serde(default)]
    pub home_dir: Option<PathBuf>,
    #[serde(default)]
    pub data_dir: PathBuf,
    /// The capability versions and feature bitmask this Patchwork speaks and accepts; zero from
    /// an older app.
    #[serde(default)]
    pub capabilities: Capabilities,
}

impl ServerInfo {
    /// Whether this Patchwork speaks at least `capability`.
    #[must_use]
    pub const fn supports(&self, capability: CapabilityVersion) -> bool {
        self.capabilities.supports(capability)
    }

    /// Whether this Patchwork advertises every feature bit in `feature`.
    #[must_use]
    pub const fn has_feature(&self, feature: Features) -> bool {
        self.capabilities.has_feature(feature)
    }
}

/// A project, as `projects.list` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub id: String,
    pub name: String,
    pub path: String,
    /// Its place in the sidebar, from 0.
    #[serde(default)]
    pub position: usize,
    /// Always 0: the app does not keep when a project was added.
    #[serde(default)]
    pub created_at: u64,
    /// Whether its folder is there, or it is on another machine.
    #[serde(default)]
    pub exists: bool,
}

/// Params naming one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectParams {
    pub project_id: String,
}

/// The settings `settings.get` gives a client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// The agent new chats start on, by its id.
    #[serde(default)]
    pub default_agent: String,
    #[serde(default, with = "wire_access_mode")]
    pub default_access_mode: AccessMode,
    #[serde(default)]
    pub show_thoughts: bool,
    #[serde(default)]
    pub terminal_shell: Option<String>,
    #[serde(default)]
    pub terminal_font_size: u32,
}

/// An agent, as `agents.list` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    /// Its id, such as `claude` or `codex`.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub signed_in: Option<bool>,
    #[serde(default)]
    pub path: Option<String>,
}

/// Params naming one agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentParams {
    /// Its id, such as `claude` or `codex`.
    pub agent: String,
}

/// A model an agent offers, as `models.list` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    /// Its id; none for the agent's own default.
    #[serde(default)]
    pub id: Option<String>,
    pub label: String,
    /// Superseded by a newer model.
    #[serde(default)]
    pub legacy: bool,
}
