//! Grok's plan usage, from `grok usage --json` (Grok 2.0+) or its `x.ai/billing` ACP extension
//! method (Grok 1.x).
//!
//! Grok reports its subscription tier, the current billing period, and (on accounts that have
//! used any of the allowance) the included credit usage as a percentage. Missing usage on a
//! period the backend reported is zero used, the same reading Grok's own clients make: the
//! backend omits zero-valued scalars.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::core::Error;
use crate::core::provider::AgentKind;
use crate::core::usage::{ProviderUsage, UsageWindow};
use crate::platform::files::paths::home_dir;
use crate::platform::now_ms;
use crate::platform::time::parse_rfc3339_ms;
use crate::providers::core::probe_command;

use super::acp::REQUEST_TIMEOUT;
use super::cli::grok_command_in;
use super::probe::{billing, profile_signed_in, signed_in};

/// Runs `grok usage --json` for `profile` (or the user's own `~/.grok` when None) and returns its
/// parsed JSON payload. Supported on Grok Build 2.x (daemon route).
pub(crate) fn cli_usage_json(profile: Option<&Path>) -> Result<Value, String> {
    let mut cmd = grok_command_in(profile).map_err(|e| e.to_string())?;
    cmd.current_dir(home_dir().unwrap_or_else(|| PathBuf::from(".")));
    let output = probe_command(cmd, &["usage", "--json"], REQUEST_TIMEOUT, |_| false)
        .ok_or_else(|| "Grok usage did not answer in time".to_string())?;
    let stdout = output.stdout.trim();
    if output.success && !stdout.is_empty() {
        return serde_json::from_str::<Value>(stdout)
            .map_err(|e| format!("Could not parse Grok usage JSON: {e}"));
    }
    let detail = output
        .stderr
        .lines()
        .chain(output.stdout.lines())
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("Could not read Grok usage");
    Err(detail.to_string())
}

/// Loads Grok's plan usage for `profile`, or for the user's own `~/.grok` when None.
///
/// Tries `grok usage --json` first (Grok Build 2.x, where `_x.ai/billing` was removed), then
/// falls back to the `_x.ai/billing` ACP extension method for Grok 1.x.
///
/// # Errors
///
/// Returns an error when Grok is not signed in, its CLI is unavailable, or both usage queries
/// fail.
pub fn usage(profile: Option<&Path>, out: ProviderUsage) -> Result<ProviderUsage, Error> {
    let signed = match profile {
        Some(profile) => profile_signed_in(profile),
        None => signed_in(),
    };
    if !signed {
        return Err("Sign in to Grok to see its usage".into());
    }
    let cli_err = match cli_usage_json(profile) {
        Ok(value) => match apply_cli(AgentKind::Grok, &value, out.clone()) {
            Ok(parsed) => return Ok(parsed),
            Err(err) => err.to_string(),
        },
        Err(err) => err,
    };
    match billing(profile) {
        Ok(value) => Ok(apply(AgentKind::Grok, &value, out)),
        Err(billing_err) => {
            if billing_err.to_lowercase().contains("method not found") {
                Err(cli_err.into())
            } else {
                Err(billing_err.into())
            }
        }
    }
}

/// Fills `out` from a `grok usage --json` response (Grok Build 2.x).
///
/// # Errors
///
/// Returns an error when the payload is unrecognized or reports a partial failure with no usable
/// billing data.
pub fn apply_cli(
    kind: AgentKind,
    value: &Value,
    mut out: ProviderUsage,
) -> Result<ProviderUsage, Error> {
    if value.get("config").is_some_and(Value::is_object) && value.get("status").is_none() {
        return Ok(apply(kind, value, out));
    }
    let now = now_ms();
    let status = value["status"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match status {
        Some("managedByTeam" | "selfMetered") => {
            out.kind = kind;
            out.updated_at = Some(now);
            out.error = Some("Usage limits are managed by your team.".into());
            return Ok(out);
        }
        Some("apiKey") => {
            out.kind = kind;
            out.updated_at = Some(now);
            out.error = Some("API key usage is billed through the xAI console.".into());
            return Ok(out);
        }
        Some("modelEndpoint") => {
            out.kind = kind;
            out.updated_at = Some(now);
            out.error = Some("Usage limits are not tracked for custom model endpoints.".into());
            return Ok(out);
        }
        Some("noBillingData") => {
            out.kind = kind;
            out.updated_at = Some(now);
            out.error = Some("No billing usage data for this Grok account.".into());
            return Ok(out);
        }
        Some("ok") => {}
        Some(other) => {
            return Err(format!("Unexpected Grok usage status: {other}").into());
        }
        None if value["ok"].as_bool() == Some(true) => {}
        None => {
            return Err("Unrecognized Grok usage response".into());
        }
    }

    out.plan = text(&value["plan"])
        .or_else(|| text(&value["plan"]["name"]))
        .or(out.plan);

    let end = value["resetsAt"].as_str().and_then(parse_rfc3339_ms);
    let percent = value["usedPercent"]
        .as_f64()
        .filter(|amount| amount.is_finite());
    let period = value["period"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let label = match period {
        Some(p) if p.eq_ignore_ascii_case("weekly") => Some("Weekly"),
        Some(p) if p.eq_ignore_ascii_case("monthly") => Some("Monthly"),
        Some(_) => Some("Weekly"),
        None => (percent.is_some() || end.is_some()).then_some("Weekly"),
    };
    if let Some(label) = label
        && (percent.is_some() || end.is_some() || period.is_some())
    {
        let expired = end.is_some_and(|at| at <= now);
        let used_percent = if expired {
            0.0
        } else {
            percent.unwrap_or(0.0).clamp(0.0, 100.0)
        };
        out.windows = vec![UsageWindow {
            label: label.to_string(),
            group: None,
            used_percent,
            resets_at: (!expired).then_some(end).flatten(),
            disabled: false,
        }];
    } else if let Some(windows) = value["windows"].as_array() {
        for window in windows {
            let label = match window["type"]
                .as_str()
                .or_else(|| window["period"].as_str())
            {
                Some(kind) if kind.eq_ignore_ascii_case("monthly") => "Monthly",
                _ => "Weekly",
            };
            let w_end = window["resetsAt"].as_str().and_then(parse_rfc3339_ms);
            let w_percent = window["usedPercent"]
                .as_f64()
                .filter(|amount| amount.is_finite());
            if w_percent.is_none() && w_end.is_none() {
                continue;
            }
            let expired = w_end.is_some_and(|at| at <= now);
            let used_percent = if expired {
                0.0
            } else {
                w_percent.unwrap_or(0.0).clamp(0.0, 100.0)
            };
            out.windows.push(UsageWindow {
                label: label.to_string(),
                group: None,
                used_percent,
                resets_at: (!expired).then_some(w_end).flatten(),
                disabled: false,
            });
        }
    }

    if let Some(credits) = cli_credits(value) {
        out.credits = Some(credits);
    }

    if out.windows.is_empty()
        && out.plan.is_none()
        && out.credits.is_none()
        && let Some(failure) = text(&value["partialFailure"])
    {
        return Err(failure.into());
    }
    if out.plan.is_some() || !out.windows.is_empty() || out.credits.is_some() {
        out.updated_at = Some(now);
    }
    out.kind = kind;
    Ok(out)
}

fn cli_credits(value: &Value) -> Option<String> {
    if let Some(prepaid) = cents(&value["prepaidBalance"]).or_else(|| {
        value["prepaid"]["balance"]
            .as_f64()
            .filter(|amount| amount.is_finite())
    }) && prepaid > 0.0
    {
        return Some(format!("${prepaid:.2} prepaid credits"));
    }
    let payg = &value["payAsYouGo"];
    match payg["mode"].as_str() {
        Some("limited") => {
            let used = cents(&payg["usedCents"]).unwrap_or(0.0);
            let limit = cents(&payg["limitCents"]).filter(|&limit| limit > 0.0)?;
            Some(format!("${used:.2} / ${limit:.2} on-demand"))
        }
        Some("unlimited" | "noPersonalLimit") => match cents(&payg["usedCents"]) {
            Some(used) if used > 0.0 => Some(format!("${used:.2} on-demand")),
            _ => Some("On-demand enabled".into()),
        },
        _ => None,
    }
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(String::from)
}

/// Fills `out` from a `x.ai/billing` response.
#[must_use]
pub fn apply(kind: AgentKind, value: &Value, mut out: ProviderUsage) -> ProviderUsage {
    let now = now_ms();
    out.plan = value["subscription_tier"]
        .as_str()
        .map(str::trim)
        .filter(|plan| !plan.is_empty())
        .map(String::from)
        .or(out.plan);

    let config = &value["config"];
    let period = &config["currentPeriod"];
    let end = period["end"]
        .as_str()
        .and_then(parse_rfc3339_ms)
        .or_else(|| {
            config["billingPeriodEnd"]
                .as_str()
                .and_then(parse_rfc3339_ms)
        });
    let start = period["start"]
        .as_str()
        .and_then(parse_rfc3339_ms)
        .or_else(|| {
            config["billingPeriodStart"]
                .as_str()
                .and_then(parse_rfc3339_ms)
        });
    let label = period_label(period["type"].as_str(), start, end);
    let percent = config["creditUsagePercent"].as_f64().or_else(|| {
        let limit = cents(&config["monthlyLimit"])?;
        let used = cents(&config["used"])?;
        (limit > 0.0).then(|| (used / limit * 100.0).clamp(0.0, 100.0))
    });
    // A reported period with no percentage is zero used, as Grok's own clients read it.
    let has_period = end.is_some() || period["type"].is_string() || start.is_some();
    if let Some(label) = label
        && (percent.is_some() || has_period)
    {
        let expired = end.is_some_and(|at| at <= now);
        let used_percent = if expired {
            0.0
        } else {
            percent.unwrap_or(0.0).clamp(0.0, 100.0)
        };
        out.windows = vec![UsageWindow {
            label: label.to_string(),
            group: None,
            used_percent,
            resets_at: (!expired).then_some(end).flatten(),
            disabled: false,
        }];
    }
    if let Some(prepaid) = cents(&config["prepaidBalance"])
        && prepaid > 0.0
    {
        out.credits = Some(format!("${prepaid:.2} prepaid credits"));
    }
    if out.plan.is_some() || !out.windows.is_empty() || out.credits.is_some() {
        out.updated_at = Some(now);
    }
    out.kind = kind;
    out
}

/// The name of the billing period Grok reports: its own weekly or monthly cycle.
fn period_label(kind: Option<&str>, start: Option<u64>, end: Option<u64>) -> Option<&'static str> {
    match kind {
        Some("USAGE_PERIOD_TYPE_WEEKLY") => return Some("Weekly"),
        Some("USAGE_PERIOD_TYPE_MONTHLY") => return Some("Monthly"),
        Some(_) => {}
        None => {
            if start.is_none() && end.is_none() {
                return None;
            }
        }
    }
    let span = match (start, end) {
        (Some(start), Some(end)) if end > start => end - start,
        _ => 0,
    };
    if span >= 20 * 24 * 3_600_000 {
        Some("Monthly")
    } else {
        Some("Weekly")
    }
}

/// A `Cent` value as dollars, accepting both `5` and `{"val": 5}`.
fn cents(value: &Value) -> Option<f64> {
    let amount = value
        .as_f64()
        .or_else(|| value["val"].as_f64())
        .filter(|amount| amount.is_finite());
    amount.map(|amount| amount / 100.0)
}
