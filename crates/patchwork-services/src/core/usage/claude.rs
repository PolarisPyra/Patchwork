//! Claude's usage limits, as its own CLI reports them while it runs.
//!
//! Anthropic's terms do not permit third-party applications to collect, store or intermediate
//! Claude.ai credentials or session tokens, so Patchwork never reads Claude Code's credential
//! file and never calls a usage endpoint with its token. Claude Code reports its session and
//! weekly limits in the stream it writes (`rate_limit_event`), and those readings are what the
//! interface shows, per account.

use crate::core::usage::{ProviderUsage, UsageWindow};
use crate::core::system::now_ms;

use super::types::SESSION_LABEL;

/// What Patchwork shows when Claude Code has not reported any limits yet for this account.
pub(super) const NOT_REPORTED: &str =
    "Claude Code reports its limits while it runs. Start a task to see the limits it reports.";

/// No live usage call exists for Claude within Anthropic's terms: the reading stays empty until
/// Claude Code's own events fill it, and says so instead of guessing.
pub(super) fn usage(mut out: ProviderUsage) -> ProviderUsage {
    if out.windows.is_empty() {
        out.error = Some(NOT_REPORTED.into());
    }
    out
}

const WINDOWS: [(&str, &str); 6] = [
    ("five_hour", SESSION_LABEL),
    ("seven_day", "Weekly"),
    ("seven_day_opus", "Weekly · Opus"),
    ("seven_day_sonnet", "Weekly · Sonnet"),
    ("seven_day_oauth_apps", "Weekly · OAuth apps"),
    ("seven_day_cowork", "Weekly · Cowork"),
];

/// The account Claude Code's own folder is signed in to, as it names it.
///
/// Only the identity metadata `.claude.json` holds is read, never a token.
pub(super) fn account() -> Option<String> {
    crate::providers::claude::identity(None).account_id
}

/// The files Claude Code keeps its sign-in in, watched for changes.
pub(super) fn account_files() -> Vec<std::path::PathBuf> {
    let mut files = vec![crate::providers::claude::settings_file()];
    files.extend(crate::providers::claude::home().map(|h| h.join(".credentials.json")));
    files
}

#[must_use]
pub fn windows_from_event(info: &serde_json::Value) -> Vec<UsageWindow> {
    let now = now_ms();
    if let Some(kind) = info["rateLimitType"].as_str() {
        let label = match kind {
            "overage" => "Extra usage",
            other => match WINDOWS.iter().find(|(k, _)| *k == other) {
                Some((_, label)) => *label,
                None => return Vec::new(),
            },
        };
        let rejected = info["status"].as_str() == Some("rejected");
        let used_percent = match info["utilization"].as_f64() {
            Some(u) if rejected && u == 0.0 => 100.0,
            Some(u) if u <= 1.0 => (u * 100.0).clamp(0.0, 100.0),
            Some(u) => u.clamp(0.0, 100.0),
            None if rejected => 100.0,
            None => return Vec::new(),
        };
        let resets_at = info["resetsAt"]
            .as_u64()
            .filter(|&s| s > 0)
            .map(|s| if s > 1_000_000_000_000 { s } else { s * 1000 });
        let expired = resets_at.is_some_and(|at| at <= now);
        return vec![UsageWindow {
            label: label.into(),
            group: None,
            used_percent: if expired { 0.0 } else { used_percent },
            resets_at: resets_at.filter(|_| !expired),
            disabled: false,
        }];
    }

    let reported = &info["unifiedWindows"];
    WINDOWS
        .iter()
        .filter_map(|(key, label)| {
            let w = &reported[*key];
            let raw = w["utilization"].as_f64()?;
            let used = if raw <= 1.0 { raw * 100.0 } else { raw };
            let resets_at = w["resetsAt"]
                .as_u64()
                .filter(|&s| s > 0)
                .map(|s| if s > 1_000_000_000_000 { s } else { s * 1000 });
            let expired = resets_at.is_some_and(|at| at <= now);
            Some(UsageWindow {
                label: (*label).into(),
                group: None,
                used_percent: if expired { 0.0 } else { used.clamp(0.0, 100.0) },
                resets_at: resets_at.filter(|_| !expired),
                disabled: false,
            })
        })
        .collect()
}
