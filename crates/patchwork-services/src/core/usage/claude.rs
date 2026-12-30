//! Claude subscription limits from the claude.ai OAuth usage endpoint, using
//! the token Claude Code stored when the user signed in.

use crate::core::system::Locked;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::provider::claude::{credentials, home, refresh_sign_in, settings_file};
use crate::core::system::time::parse_rfc3339_ms;
use crate::core::system::now_ms;
use crate::core::usage::{UsageWindow, ProviderUsage};
use super::{Failure, RATE_LIMIT_BACKOFF};
use super::types::SESSION_LABEL;

const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const PROFILE_URL: &str = "https://api.anthropic.com/api/oauth/profile";
/// The plan changes rarely, so the profile is asked for at most this often.
const PLAN_FRESH_FOR: Duration = Duration::from_secs(6 * 60 * 60);

/// When the live plan was last read, and what it said (None if the read failed).
static LIVE_PLAN: Mutex<Option<(Instant, Option<String>)>> = Mutex::new(None);

const WINDOWS: [(&str, &str); 6] = [
    ("five_hour", SESSION_LABEL),
    ("seven_day", "Weekly"),
    ("seven_day_opus", "Weekly · Opus"),
    ("seven_day_sonnet", "Weekly · Sonnet"),
    ("seven_day_oauth_apps", "Weekly · OAuth apps"),
    ("seven_day_cowork", "Weekly · Cowork"),
];

pub(super) fn usage(mut out: ProviderUsage) -> Result<ProviderUsage, Failure> {
    let mut creds = credentials().ok_or("Not signed in with a Claude subscription")?;
    if expired(&creds) {
        refresh_sign_in();
        creds = credentials().ok_or("Not signed in with a Claude subscription")?;
    }
    if expired(&creds) {
        return Err("Sign-in expired, run `claude` to refresh it".into());
    }
    let mut token = creds["claudeAiOauth"]["accessToken"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or("Not signed in with a Claude subscription")?
        .to_owned();
    out.plan = creds["claudeAiOauth"]["subscriptionType"]
        .as_str()
        .map(String::from);

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut response = call_usage(&agent, &token)?;
    if response.status().as_u16() == 401 {
        refresh_sign_in();
        if let Some(refreshed) = credentials()
            && !expired(&refreshed)
            && let Some(next_token) = refreshed["claudeAiOauth"]["accessToken"]
                .as_str()
                .filter(|t| !t.is_empty())
        {
            if let Some(plan) = refreshed["claudeAiOauth"]["subscriptionType"].as_str() {
                out.plan = Some(plan.to_owned());
            }
            next_token.clone_into(&mut token);
            response = call_usage(&agent, &token)?;
        }
    }
    match response.status().as_u16() {
        200..=299 => {}
        401 => return Err("Sign-in expired, run `claude` to refresh it".into()),
        429 => {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse().ok())
                .map_or(RATE_LIMIT_BACKOFF, Duration::from_secs);
            let minutes = retry_after.as_secs().div_ceil(60).max(1);
            return Err(Failure {
                message: format!(
                    "Anthropic is rate-limiting usage checks; trying again in about {minutes} min"
                ),
                retry_after: Some(retry_after),
            });
        }
        code => return Err(format!("Couldn't load usage (HTTP {code})").into()),
    }
    let body: Value = response
        .body_mut()
        .read_json()
        .map_err(|e| format!("Couldn't load usage: {e}"))?;
    let now = now_ms();
    out.windows = windows(&body, now);
    out.updated_at = Some(now);
    if let Some(plan) = live_plan_for(&agent, &token) {
        out.plan = Some(plan);
    }
    Ok(out)
}

fn call_usage(
    agent: &ureq::Agent,
    token: &str,
) -> Result<ureq::http::Response<ureq::Body>, Failure> {
    agent
        .get(USAGE_URL)
        .header("Authorization", &format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .call()
        .map_err(|e| Failure::from(format!("Couldn't load usage: {e}")))
}

/// Whether the access token in `creds` has expired. Claude Code refreshes it only when it runs.
fn expired(creds: &Value) -> bool {
    creds["claudeAiOauth"]["expiresAt"]
        .as_u64()
        .is_some_and(|exp| exp < now_ms())
}

/// The live plan, asked for at most once per `PLAN_FRESH_FOR`, failures included,
/// so a rate-limited profile request is not repeated on every usage refresh.
fn live_plan_for(agent: &ureq::Agent, token: &str) -> Option<String> {
    let mut cache = LIVE_PLAN.locked();
    if let Some((at, plan)) = cache.as_ref()
        && at.elapsed() < PLAN_FRESH_FOR
    {
        return plan.clone();
    }
    let plan = agent
        .get(PROFILE_URL)
        .header("Authorization", &format!("Bearer {token}"))
        .header("anthropic-beta", "oauth-2025-04-20")
        .call()
        .ok()
        .filter(|r| r.status().is_success())
        .and_then(|mut r| r.body_mut().read_json::<Value>().ok())
        .and_then(|profile| live_plan(&profile));
    *cache = Some((Instant::now(), plan.clone()));
    plan
}

/// e.g. "max 5x" from organization type "`claude_max`" and tier "`default_claude_max_5x`".
fn live_plan(profile: &Value) -> Option<String> {
    let org = &profile["organization"];
    let plan = org["organization_type"]
        .as_str()?
        .trim_start_matches("claude_");
    let multiplier = org["rate_limit_tier"]
        .as_str()
        .and_then(|tier| tier.rsplit('_').next())
        .filter(|m| m.ends_with('x') && m[..m.len() - 1].parse::<u32>().is_ok());
    Some(match multiplier {
        Some(m) => format!("{plan} {m}"),
        None => plan.to_string(),
    })
}

/// The account Claude Code is signed in to, as it names it. Reads no token.
pub(super) fn account() -> Option<String> {
    let text = std::fs::read_to_string(settings_file()).ok()?;
    let config: Value = serde_json::from_str(&text).ok()?;
    config["oauthAccount"]["accountUuid"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// The files Claude Code keeps its sign-in in.
pub(super) fn account_files() -> Vec<std::path::PathBuf> {
    let mut files = vec![settings_file()];
    files.extend(home().map(|h| h.join(".credentials.json")));
    files
}

/// Drops the live plan, so the next usage read asks for the account signed in now.
pub(super) fn forget_plan() {
    *LIVE_PLAN.locked() = None;
}

/// The plan Claude Code stored at sign-in.
pub fn stored_plan() -> Option<String> {
    credentials()?["claudeAiOauth"]["subscriptionType"]
        .as_str()
        .map(String::from)
}

#[must_use]
pub fn windows_from_event(info: &Value) -> Vec<UsageWindow> {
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

fn windows(body: &Value, now: u64) -> Vec<UsageWindow> {
    let mut out: Vec<UsageWindow> = WINDOWS
        .iter()
        .filter_map(|(key, label)| {
            let w = &body[*key];
            let used = w["utilization"].as_f64()?;
            let resets_at = w["resets_at"].as_str().and_then(parse_rfc3339_ms);
            let expired = resets_at.is_some_and(|at| at <= now);
            Some(UsageWindow {
                label: (*label).into(),
                group: None,
                used_percent: if expired { 0.0 } else { used.clamp(0.0, 100.0) },
                resets_at: resets_at.filter(|_| !expired),
                disabled: false,
            })
        })
        .collect();
    for limit in body["limits"].as_array().into_iter().flatten() {
        if limit["kind"] != "weekly_scoped" {
            continue;
        }
        let (Some(model), Some(used_percent)) = (
            limit["scope"]["model"]["display_name"].as_str(),
            limit["percent"].as_f64(),
        ) else {
            continue;
        };
        let label = format!("Weekly · {model}");
        if out.iter().any(|w| w.label == label) {
            continue;
        }
        let resets_at = limit["resets_at"].as_str().and_then(parse_rfc3339_ms);
        let expired = resets_at.is_some_and(|at| at <= now);
        out.push(UsageWindow {
            label,
            group: None,
            used_percent: if expired {
                0.0
            } else {
                used_percent.clamp(0.0, 100.0)
            },
            resets_at: resets_at.filter(|_| !expired),
            disabled: false,
        });
    }
    let extra = &body["extra_usage"];
    if extra["is_enabled"].as_bool() == Some(true)
        && extra["monthly_limit"].as_f64().is_some_and(|l| l > 0.0)
        && let Some(used_percent) = extra["utilization"].as_f64()
    {
        let resets_at = extra["resets_at"].as_str().and_then(parse_rfc3339_ms);
        let expired = resets_at.is_some_and(|at| at <= now);
        out.push(UsageWindow {
            label: "Extra usage".into(),
            group: None,
            used_percent: if expired {
                0.0
            } else {
                used_percent.clamp(0.0, 100.0)
            },
            resets_at: resets_at.filter(|_| !expired),
            disabled: false,
        });
    }
    out
}
