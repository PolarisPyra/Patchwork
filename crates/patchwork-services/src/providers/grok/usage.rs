//! Grok's plan usage, from its official `x.ai/billing` ACP extension method.
//!
//! Grok reports its subscription tier, the current billing period, and (on accounts that have
//! used any of the allowance) the included credit usage as a percentage. Missing usage on a
//! period the backend reported is zero used, the same reading Grok's own clients make: the
//! backend omits zero-valued scalars.

use std::path::Path;

use serde_json::Value;

use crate::core::Error;
use crate::core::provider::AgentKind;
use crate::platform::now_ms;
use crate::platform::time::parse_rfc3339_ms;
use crate::core::usage::{ProviderUsage, UsageWindow};

use super::probe::{billing, profile_signed_in, signed_in};

/// Loads Grok's plan usage for `profile`, or for the user's own `~/.grok` when None.
///
/// # Errors
///
/// Returns an error when Grok is not signed in, its CLI is unavailable, or the billing lookup
/// fails.
pub fn usage(profile: Option<&Path>, out: ProviderUsage) -> Result<ProviderUsage, Error> {
    let signed = match profile {
        Some(profile) => profile_signed_in(profile),
        None => signed_in(),
    };
    if !signed {
        return Err("Sign in to Grok to see its usage".into());
    }
    let value = billing(profile).map_err(Error::from)?;
    Ok(apply(AgentKind::Grok, &value, out))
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
