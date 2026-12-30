use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::core::Error;
use crate::core::system::now_ms;
use crate::core::system::time::parse_rfc3339_ms;
use crate::core::usage::{ProviderUsage, UsageWindow};
use crate::platform::files::paths::home_dir;

use super::types::SESSION_LABEL;

const DEFAULT_URLS: [&str; 2] = [
    "https://api.kimi.com/coding/v1/usages",
    "https://api.kimi.ai/coding/v1/usages",
];

pub(super) fn usage(mut out: ProviderUsage) -> Result<ProviderUsage, Error> {
    let Some(token) = access_token() else {
        return Ok(out);
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .http_status_as_error(false)
        .build()
        .into();

    let urls = usage_urls();
    let mut body: Option<Value> = None;
    let mut last_status: Option<u16> = None;
    for url in &urls {
        let mut response = match agent
            .get(url)
            .header("Authorization", &format!("Bearer {token}"))
            .call()
        {
            Ok(resp) => resp,
            Err(e) => {
                if urls.len() == 1 {
                    return Err(format!("Couldn't load Kimi usage: {e}").into());
                }
                continue;
            }
        };
        let status = response.status().as_u16();
        last_status = Some(status);
        if (200..=299).contains(&status) {
            body = Some(
                response
                    .body_mut()
                    .read_json()
                    .map_err(|e| format!("Couldn't load Kimi usage: {e}"))?,
            );
            break;
        }
        if !matches!(status, 401 | 403 | 404) {
            return Err(format!("Couldn't load Kimi usage (HTTP {status})").into());
        }
    }

    let Some(body) = body else {
        if matches!(last_status, Some(401 | 403 | 404)) {
            return Ok(out);
        }
        return Err("Couldn't load Kimi usage".into());
    };

    let now = now_ms();
    out.plan = parse_plan(&body);
    out.windows = parse_windows(&body, now);
    if !out.windows.is_empty() {
        out.updated_at = Some(now);
    }
    Ok(out)
}

fn usage_urls() -> Vec<String> {
    if let Ok(base) = std::env::var("KIMI_CODE_BASE_URL")
        && !base.trim().is_empty()
    {
        return vec![format!("{}/usages", base.trim().trim_end_matches('/'))];
    }
    DEFAULT_URLS.into_iter().map(String::from).collect()
}

fn parse_plan(body: &Value) -> Option<String> {
    let raw = body["user"]["membership"]["level"]
        .as_str()
        .or_else(|| body["membership"]["level"].as_str())
        .or_else(|| body["plan"].as_str())?
        .trim();
    if raw.is_empty() {
        return None;
    }
    let trimmed = raw
        .strip_prefix("LEVEL_")
        .or_else(|| raw.strip_prefix("level_"))
        .unwrap_or(raw);
    Some(trimmed.replace('_', " ").to_ascii_lowercase())
}

fn parse_windows(body: &Value, now: u64) -> Vec<UsageWindow> {
    let mut out = Vec::new();

    for entry in body["limits"].as_array().into_iter().flatten() {
        let label = entry["window"]["duration"].as_u64().map_or_else(
            || SESSION_LABEL.into(),
            |duration| {
                let minutes = match entry["window"]["timeUnit"].as_str() {
                    Some("TIME_UNIT_HOUR") => duration * 60,
                    Some("TIME_UNIT_DAY") => duration * 1440,
                    Some("TIME_UNIT_SECOND") => (duration / 60).max(1),
                    _ => duration,
                };
                super::window_label(minutes)
            },
        );
        if let Some(window) = parse_detail_window(&entry["detail"], label, now)
            && !out.iter().any(|w: &UsageWindow| w.label == window.label)
        {
            out.push(window);
        }
    }

    if body["usage"].is_object() {
        let reset = reset_ms(&body["usage"]);
        let label = if reset.is_some_and(|at| at.saturating_sub(now) > 8 * 24 * 3_600_000) {
            "Monthly".to_string()
        } else {
            "Weekly".to_string()
        };
        if let Some(window) = parse_detail_window(&body["usage"], label, now)
            && !out.iter().any(|w| w.label == window.label)
        {
            out.push(window);
        }
    }

    if let Some(usages) = body["usages"].as_object() {
        let month_key = if usages.contains_key("limit_month_code") {
            "limit_month_code"
        } else {
            "limit_month_total"
        };
        for (key, label) in [
            ("limit_5h", SESSION_LABEL),
            ("limit_week", "Weekly"),
            (month_key, "Monthly"),
        ] {
            let Some(item) = usages.get(key) else {
                continue;
            };
            if out.iter().any(|w| w.label == label) {
                continue;
            }
            if let Some(window) = parse_ratio_window(item, label, now) {
                out.push(window);
            }
        }
    }

    out
}

fn parse_detail_window(detail: &Value, label: String, now: u64) -> Option<UsageWindow> {
    let used_percent = if let Some(p) = number(&detail["usedPercent"])
        .or_else(|| number(&detail["used_percent"]))
        .or_else(|| number(&detail["used_ratio"]).map(|r| r * 100.0))
    {
        p
    } else {
        let limit = number(&detail["limit"]).filter(|&l| l > 0.0)?;
        if let Some(used) = number(&detail["used"]) {
            (used / limit) * 100.0
        } else {
            let remaining = number(&detail["remaining"])?;
            ((limit - remaining) / limit) * 100.0
        }
    };
    let resets_at = reset_ms(detail);
    let expired = resets_at.is_some_and(|at| at <= now);
    Some(UsageWindow {
        label,
        group: None,
        used_percent: if expired {
            0.0
        } else {
            used_percent.clamp(0.0, 100.0)
        },
        resets_at: resets_at.filter(|_| !expired),
        disabled: false,
    })
}

fn parse_ratio_window(item: &Value, label: &str, now: u64) -> Option<UsageWindow> {
    let ratio = number(&item["used_ratio"]).or_else(|| number(&item["usedRatio"]))?;
    let used_percent = if ratio <= 1.0 { ratio * 100.0 } else { ratio };
    let resets_at = reset_ms(item);
    let expired = resets_at.is_some_and(|at| at <= now);
    Some(UsageWindow {
        label: label.into(),
        group: None,
        used_percent: if expired {
            0.0
        } else {
            used_percent.clamp(0.0, 100.0)
        },
        resets_at: resets_at.filter(|_| !expired),
        disabled: false,
    })
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse::<f64>().ok())
}

fn reset_ms(value: &Value) -> Option<u64> {
    value["resetTime"]
        .as_str()
        .or_else(|| value["reset_time"].as_str())
        .or_else(|| value["resetsAt"].as_str())
        .and_then(parse_rfc3339_ms)
        .or_else(|| {
            let ts = value["resetTime"]
                .as_u64()
                .or_else(|| value["reset_time"].as_u64())
                .or_else(|| value["resetsAt"].as_u64())?;
            (ts > 0).then_some(if ts > 1_000_000_000_000 {
                ts
            } else {
                ts * 1000
            })
        })
}

fn credential_paths() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(custom) = std::env::var_os("KIMI_CODE_HOME").map(PathBuf::from) {
        dirs.push(custom);
    }
    if let Some(home) = home_dir() {
        dirs.push(home.join(".kimi-code"));
        dirs.push(home.join(".kimi"));
    }
    dirs.into_iter()
        .map(|d| d.join("credentials").join("kimi-code.json"))
        .collect()
}

fn access_token() -> Option<String> {
    for path in credential_paths() {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(creds) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if let Some(token) = creds["access_token"]
            .as_str()
            .or_else(|| creds["accessToken"].as_str())
            .or_else(|| creds["token"].as_str())
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            return Some(token.to_owned());
        }
    }
    std::env::var("KIMI_API_KEY")
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

pub(super) fn account() -> Option<String> {
    for path in credential_paths() {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        return Some(format!("{}:{modified}:{}", path.display(), meta.len()));
    }
    std::env::var("KIMI_API_KEY")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| format!("env:{}", v.len()))
}

pub(super) fn account_files() -> Vec<PathBuf> {
    credential_paths()
}
