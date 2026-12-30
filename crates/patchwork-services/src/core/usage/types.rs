//! Subscription usage limits per provider.

use serde::Serialize;

use crate::core::provider::AgentKind;

/// What every provider's 5-hour window is called, Claude's name for it, so the limits read
/// alike from provider to provider.
pub(super) const SESSION_LABEL: &str = "Session (5h)";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    pub used_percent: f64,
    pub resets_at: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
}

impl UsageWindow {
    #[must_use]
    pub fn remaining_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }

    #[must_use]
    pub fn is_five_hour(&self) -> bool {
        self.label == SESSION_LABEL
    }

    #[must_use]
    pub fn same_slot(&self, other: &Self) -> bool {
        self.group == other.group && self.label == other.label
    }
}

/// Subscription usage limits for one agent, as reported by its provider.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUsage {
    pub kind: AgentKind,
    /// e.g. "max", "plus".
    pub plan: Option<String>,
    pub windows: Vec<UsageWindow>,
    /// Why no windows are shown, e.g. "Not signed in".
    pub error: Option<String>,
    /// When the provider last reported these numbers (epoch ms).
    pub updated_at: Option<u64>,
    /// While the provider is rate-limiting usage checks, when it allows the next one (epoch ms).
    pub retry_at: Option<u64>,
}
