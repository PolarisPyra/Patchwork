//! Antigravity's quota, from its own `/usage` command, read the way its own dashboard reads it.
//!
//! agy splits the quota by model family and gives each family a weekly and a 5-hour window. It
//! reports what is *left* of each window, as a fraction and as a whole percent, and it names the
//! window by that: "Weekly Limit Remaining", "Five Hour Limit Remaining". The app calls the 5-hour
//! window "Session (5h)", as it does for Claude and Codex.

use std::path::Path;

use crate::core::Error;
use serde_json::Value;

use crate::core::provider::probe_until;
use crate::core::system::time::parse_rfc3339_ms;
use crate::core::system::now_ms;
use crate::core::provider::AgentKind;
use crate::core::usage::{ProviderUsage, UsageWindow};
use super::types::SESSION_LABEL;

/// Antigravity's quota for the added account's profile in `profile`, or for the user's own
/// sign-in when None.
pub fn usage_in(profile: Option<&Path>, mut out: ProviderUsage) -> Result<ProviderUsage, Error> {
    // Plain `agy` signs in through the browser when its sign-in has lapsed, so ask ACP first.
    let signed_in = match profile {
        Some(profile) => crate::providers::antigravity::probe::profile_signed_in(profile),
        None => crate::providers::antigravity::probe::signed_in(),
    };
    if !signed_in {
        return Err("Sign in to Antigravity to see its usage".into());
    }
    // The CLI prints one JSON object and then keeps running, so stop once that object is complete.
    let args = ["-p", "/usage", "--output-format", "json"];
    let p = match profile {
        Some(profile) => {
            let cmd = crate::providers::antigravity::cli::agy_profile_command(Some(profile))?;
            crate::providers::core::probe_command(
                cmd,
                &args,
                crate::providers::core::PROBE_TIMEOUT,
                |stdout| serde_json::from_str::<Value>(stdout.trim()).is_ok(),
            )
        }
        None => probe_until(AgentKind::Antigravity, &args, |stdout| {
            serde_json::from_str::<Value>(stdout.trim()).is_ok()
        }),
    }
    .ok_or("Antigravity's usage did not answer in time")?;
    let v: Value = serde_json::from_str(p.stdout.trim()).map_err(|_discarded| {
        let message = p.stderr.lines().last().unwrap_or("Usage could not be read");
        message.to_string()
    })?;
    if v["status"] != "SUCCESS" {
        return Err(v["error"]
            .as_str()
            .unwrap_or("Usage could not be read")
            .into());
    }
    let now = now_ms();
    let groups = v["command"]["data"]["groups"]
        .as_array()
        .into_iter()
        .flatten();
    let windows: Vec<UsageWindow> = groups
        .flat_map(|group| {
            let family = group["name"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(String::from);
            group["buckets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(move |bucket| {
                    let label = window_label(bucket["window"].as_str().unwrap_or_default());
                    if bucket["disabled"].as_bool() == Some(true) {
                        return Some(UsageWindow {
                            label,
                            group: family.clone(),
                            used_percent: 0.0,
                            resets_at: None,
                            disabled: true,
                        });
                    }
                    let left = bucket["remaining_fraction"]
                        .as_f64()
                        .map(|left| left.clamp(0.0, 1.0))?;
                    let raw_reset = bucket["reset_time"].as_str().and_then(parse_rfc3339_ms);
                    let expired = raw_reset.is_some_and(|at| at <= now);
                    let used_percent = if expired {
                        0.0
                    } else {
                        ((1.0 - left) * 100.0).clamp(0.0, 100.0)
                    };
                    let resets_at = (!expired && (left * 100.0).round() < 100.0)
                        .then_some(raw_reset)
                        .flatten();
                    Some(UsageWindow {
                        label,
                        group: family.clone(),
                        used_percent,
                        resets_at,
                        disabled: false,
                    })
                })
        })
        .collect();
    out.windows.extend(five_hour_first(windows));
    out.plan = match profile {
        Some(profile) => crate::providers::antigravity::probe::tier_in(profile),
        None => crate::core::provider::antigravity::tier(),
    };
    out.updated_at = Some(now);
    Ok(out)
}

/// agy keeps its sign-in in the system keyring and writes this file each time it signs in.
fn auth_state() -> Option<std::path::PathBuf> {
    crate::core::provider::antigravity::home().map(|h| {
        h.join("antigravity-cli")
            .join("cache")
            .join("acp-auth-state.json")
    })
}

/// When agy last wrote its sign-in state, which changes with each sign-in or sign-out.
///
/// Only the file's metadata is read: Patchwork never opens Antigravity's credential state.
pub(super) fn account() -> Option<String> {
    let path = auth_state()?;
    let meta = std::fs::metadata(&path).ok()?;
    let at = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!("{at}:{}", meta.len()))
}

/// The file agy writes when it signs in.
pub(super) fn account_files() -> Vec<std::path::PathBuf> {
    auth_state().into_iter().collect()
}

/// Drops what agy last said about its sign-in, so its status and plan are asked again.
pub(super) fn forget_sign_in() {
    crate::providers::antigravity::probe::invalidate_probe_cache();
}

/// What agy calls a window, by the token it sends: "weekly" and "5h".
fn window_label(window: &str) -> String {
    match window.trim() {
        "weekly" => "Weekly".into(),
        "5h" => SESSION_LABEL.into(),
        "" => "Limit".into(),
        other => other.into(),
    }
}

/// Puts each family's 5-hour window before its weekly one, the order Claude and Codex show, and
/// keeps the families in agy's order.
fn five_hour_first(mut windows: Vec<UsageWindow>) -> Vec<UsageWindow> {
    // Stable, so the families stay where agy put them and only swap within themselves.
    let families: Vec<Option<String>> = windows.iter().fold(Vec::new(), |mut seen, w| {
        if !seen.contains(&w.group) {
            seen.push(w.group.clone());
        }
        seen
    });
    windows.sort_by_key(|w| {
        let family = families.iter().position(|g| *g == w.group);
        (family, !w.is_five_hour())
    });
    windows
}
