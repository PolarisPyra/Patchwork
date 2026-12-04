//! Subscription usage limits per connected agent, as shown in the Usage popup.

// Rust guideline compliant 2026-10-09

use serde::{Deserialize, Serialize};

/// Params for `usage.list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UsageParams {
    /// Whether to bypass cached numbers and ask the provider again.
    pub refresh: bool,
    /// When set, read only this agent's wire ID (e.g. `"claude"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// One rate-limit window, e.g. the 5-hour session limit or weekly cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    /// What the window is called, e.g. `"Session (5h)"` or `"Weekly"`.
    pub label: String,
    /// Optional model-family group heading (e.g. for providers that split quota by model family).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Percentage used, `0.0..=100.0`.
    pub used_percent: f64,
    /// Unix epoch milliseconds when this window resets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

impl UsageWindow {
    /// Percentage remaining, `0.0..=100.0`.
    #[must_use]
    pub fn remaining_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }
}

/// Subscription usage limits and sign-in status for one connected agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsage {
    /// Wire agent ID (e.g. `"claude"`, `"codex"`, `"antigravity"`, `"opencode"`).
    pub id: String,
    /// Display name (e.g. `"Claude"`, `"Codex"`).
    pub name: String,
    /// Whether the agent's CLI/runtime is installed on the host.
    pub installed: bool,
    /// Whether the user is signed in to the agent on the host.
    pub signed_in: bool,
    /// Optional detail explaining why the agent is unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_detail: Option<String>,
    /// Plan name as reported by the provider (e.g. `"max"`, `"plus"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// Rate-limit windows reported by the provider.
    #[serde(default)]
    pub windows: Vec<UsageWindow>,
    /// Error message when reading limits failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When the provider last reported these numbers (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
    /// While rate-limiting usage checks, when the next check is allowed (epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<u64>,
}

/// Answer to `usage.list`: all requested agents' usage plus empty-state hints.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UsageSnapshot {
    /// Agents that are connected and installed (or the requested agent on single-agent refresh).
    pub agents: Vec<AgentUsage>,
    /// Whether at least one usage-capable agent is enabled in Settings on the host.
    pub configured: bool,
    /// Whether an API provider is enabled and usable on the host.
    pub api_usable: bool,
}
