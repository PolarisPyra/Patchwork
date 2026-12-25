//! Which agents there are, what each one offers, and what an installed CLI reports about itself.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Codex,
    /// Saved as "gemini" before the rename; the alias keeps those chats and settings readable.
    #[serde(alias = "gemini")]
    Antigravity,
    OpenCode,
    /// OpenAI-compatible API providers, run by Patchwork's own agent.
    Api,
    /// Qwen Code (`qwen --acp`).
    Qwen,
    /// Kimi Code (`kimi acp`).
    Kimi,
    /// Augment's Auggie (`auggie --acp`).
    Auggie,
}

impl AgentKind {
    pub const ALL: [AgentKind; 8] = [
        AgentKind::Claude,
        AgentKind::Codex,
        AgentKind::Antigravity,
        AgentKind::OpenCode,
        AgentKind::Api,
        AgentKind::Qwen,
        AgentKind::Kimi,
        AgentKind::Auggie,
    ];

    /// Whether the agent runs as an Agent Client Protocol server on stdio, as agy does.
    #[must_use]
    pub fn speaks_acp(self) -> bool {
        self == AgentKind::Antigravity || self.is_listed_acp()
    }

    /// Whether the agent is one of the ACP agents run from the shared spec table, rather than one
    /// with a module of its own.
    #[must_use]
    pub fn is_listed_acp(self) -> bool {
        matches!(self, Self::Qwen | Self::Kimi | Self::Auggie)
    }

    /// Whether the agent may be given a system prompt or a personality.
    ///
    /// Google's terms for Antigravity do not allow changing its instructions.
    #[must_use]
    pub fn takes_persona(self) -> bool {
        self != AgentKind::Antigravity
    }

    /// Whether the agent talks to the user in its thoughts rather than in text between calls.
    ///
    /// None currently do: Antigravity streams its internal thoughts via `agent_thought_chunk`
    /// separately from conversational text in `agent_message_chunk`, so its thoughts stay in
    /// collapsible thinking blocks like every other agent.
    #[must_use]
    pub fn narrates_in_thoughts(self) -> bool {
        let _ = self;
        false
    }

    /// The thinking levels the agent falls back to when a model does not report its own.
    ///
    /// CLI and ACP agents report per-model efforts from their official catalogs and session
    /// options, so Patchwork does not guess them. OpenAI-compatible `/models` endpoints often
    /// omit reasoning metadata, so API models without endpoint-reported efforts offer the
    /// standard reasoning effort range up through `xhigh` and `max`.
    #[must_use]
    pub fn efforts(self) -> &'static [&'static str] {
        match self {
            AgentKind::Api => &["low", "medium", "high", "xhigh", "max"],
            _ => &[],
        }
    }

    #[must_use]
    pub fn allows_effort(self, effort: &str) -> bool {
        !matches!(self, Self::Codex | Self::Api)
            || !["persistent", "persistent-live"]
                .iter()
                .any(|level| level.eq_ignore_ascii_case(effort.trim()))
    }

    /// The thinking levels `model` takes: its own, as `models` lists them (including the
    /// `"Default"` entry when `model` is `None`), else the agent's fallback.
    #[must_use]
    pub fn model_efforts(self, model: Option<&str>, models: Option<&[ModelOption]>) -> Vec<String> {
        models
            .and_then(|list| list.iter().find(|m| m.id.as_deref() == model))
            .and_then(|m| m.efforts.clone())
            .unwrap_or_else(|| {
                self.efforts()
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect()
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    pub kind: AgentKind,
    pub installed: bool,
    pub version: Option<String>,
    pub signed_in: bool,
    /// Human-readable one-liner, e.g. "Signed in with claude.ai" or "Not installed".
    pub detail: String,
}

/// A model the user can pick for an agent. `id: None` is the CLI's own default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelOption {
    pub id: Option<String>,
    pub label: String,
    /// Configured CLI default; not a claim about a resumed session's runtime model.
    pub default_model: Option<String>,
    /// Superseded model, listed under the picker's "Legacy models" section.
    pub is_legacy: bool,
    /// The thinking levels this model takes, as its CLI reports them.
    ///
    /// `None` when the CLI does not say, so the picker offers the levels its agent shares; an
    /// empty list when the model takes none, so the picker offers no level for it.
    pub efforts: Option<Vec<String>>,
    /// How many tokens the model's context holds, as its CLI's catalog reports it.
    ///
    /// `None` when the catalog does not say, so the compact picker has nothing to measure "When
    /// full" against.
    pub context_window: Option<u64>,
    /// The CLI version this model needs, when the installed CLI is older.
    pub needs_cli: Option<String>,
}

impl ModelOption {
    /// A model a catalog lists by id and name alone.
    #[must_use]
    pub fn listed(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            label: label.into(),
            default_model: None,
            is_legacy: false,
            efforts: None,
            context_window: None,
            needs_cli: None,
        }
    }
}

/// A slash command advertised by a provider CLI for this chat/workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSlashCommand {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// A feature flag of the installed Codex CLI, from `codex features list`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexFeature {
    pub name: String,
    /// `stable`, `beta`, `under development`, `deprecated`, or `removed`.
    pub stage: String,
    pub enabled: bool,
}

/// A model in the installed Codex CLI's catalog, from `codex debug models`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexModel {
    pub slug: String,
    pub display_name: String,
    pub context_window: Option<u64>,
    pub efforts: Vec<String>,
    pub speed_tiers: Vec<String>,
    pub multi_agent: Option<String>,
    /// Whether the CLI's own model picker shows it; one it hides is for internal use.
    pub listed: bool,
}

/// What the installed Codex CLI offers: its version, flags, and models.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexInfo {
    pub path: String,
    pub version: String,
    pub features: Vec<CodexFeature>,
    pub models: Vec<CodexModel>,
}

/// A feature gate of the installed Claude Code, as the CLI last cached it in `.claude.json`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeFeature {
    /// The gate's name, such as `tengu_bridge_poll_interval_ms`.
    pub name: String,
    /// The cached value as one line of JSON, shortened when it is long.
    pub value: String,
    /// Present when the gate is a plain switch.
    ///
    /// A gate that carries a setting, such as a poll interval or a variant name, has no on or off,
    /// so this is `None`.
    pub enabled: Option<bool>,
}

/// A model in the catalog Claude Code cached for the terminal.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeModel {
    pub id: String,
    pub name: String,
    pub context_window: Option<u64>,
    pub efforts: Vec<String>,
    /// Whether the model offers fast mode.
    pub fast_mode: bool,
    /// Whether a newer model of the same line, such as a later Opus, replaces it.
    pub legacy: bool,
}

/// What the installed Claude Code offers: path, version, feature gates, and models.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeInfo {
    pub path: String,
    pub version: String,
    pub features: Vec<ClaudeFeature>,
    pub models: Vec<ClaudeModel>,
}

/// A top-level setting from one of the config files OpenCode reads.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliSetting {
    pub name: String,
    /// The value in short: a plain value as it is, an object as its keys, a list as its length.
    ///
    /// Values are not shown whole, since a provider's options can hold an API key.
    pub value: String,
    /// The config file that sets it.
    pub source: String,
}

/// What an installed OpenCode or Antigravity CLI offers.
///
/// Holds its path and version, its models, and for OpenCode the settings its config files hold.
/// Neither has feature flags.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliInfo {
    pub path: String,
    pub version: String,
    pub settings: Vec<CliSetting>,
    pub models: Vec<ModelOption>,
}
