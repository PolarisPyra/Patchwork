//! What the app tells clients about itself: version, settings, agents and projects.

use std::path::PathBuf;

use patchwork_domain::projects::ProjectSort;
use serde::{Deserialize, Serialize};

use crate::capability::{Capabilities, Features};
use crate::chats::{AccessMode, wire_access_mode};

/// Monotonic per-resource change counters that advance on the server even while no WebSocket
/// client is connected, letting a resuming client detect stale state without reloading unchanged
/// collections.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncVersions {
    pub chats: u64,
    pub approvals: u64,
    pub projects: u64,
    pub settings: u64,
    pub updates: u64,
}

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
    /// Opaque identifier generated once per server run; changes across server restarts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    /// Monotonic per-resource counters for verified resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub versions: Option<SyncVersions>,
}

impl ServerInfo {
    /// Whether this Patchwork advertises every feature bit in `feature`.
    #[must_use]
    pub const fn has_feature(&self, feature: Features) -> bool {
        self.capabilities.has_feature(feature)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectFolderInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub position: usize,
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
    /// Whether the project is pinned at the top of the project list.
    #[serde(default)]
    pub pinned: bool,
    /// When the project was archived, in Unix milliseconds; none while active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<ProjectFolderInfo>,
}

/// Params naming one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectParams {
    pub project_id: String,
}

/// Params for `projects.update`: pins or archives a project.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProjectParams {
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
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
    #[serde(default, skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub default_models: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub project_sort: ProjectSort,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_sort: Option<ProjectSort>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub efforts: Option<Vec<String>>,
    /// The thinking level new chats on it start with, saved as its default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
}

/// The params of `models.default`: makes `agent` the one new chats start on, with `model`, or
/// its own default when `model` is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultModelParams {
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// The params of `models.defaultEffort`: saves the thinking level new chats on a model start
/// with, or forgets it when `effort` is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultEffortParams {
    pub agent: String,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// Where updating Patchwork on the computer stands, as `update.status` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopUpdate {
    /// Whether this copy of Patchwork can install updates itself.
    pub can_install: bool,
    pub state: DesktopUpdateState,
}

impl DesktopUpdate {
    /// The newest release the computer knows of, once a check found one.
    #[must_use]
    pub fn latest(&self) -> Option<&str> {
        match &self.state {
            DesktopUpdateState::Available { version }
            | DesktopUpdateState::Downloading { version, .. }
            | DesktopUpdateState::Ready { version } => Some(version),
            DesktopUpdateState::Idle
            | DesktopUpdateState::Checking
            | DesktopUpdateState::UpToDate
            | DesktopUpdateState::Failed { .. } => None,
        }
    }

    /// Whether a check or a download is under way, so it is worth asking again soon.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        matches!(
            self.state,
            DesktopUpdateState::Idle
                | DesktopUpdateState::Checking
                | DesktopUpdateState::Downloading { .. }
        )
    }
}

/// How the computer's update check and download stand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DesktopUpdateState {
    /// Nothing was checked yet.
    Idle,
    Checking,
    UpToDate,
    /// A newer release, not downloaded yet.
    Available {
        version: String,
    },
    Downloading {
        version: String,
        downloaded: u64,
        /// The download's size, when the server says it.
        #[serde(default)]
        total: Option<u64>,
    },
    /// Installed; it runs once Patchwork restarts.
    Ready {
        version: String,
    },
    Failed {
        message: String,
    },
}
