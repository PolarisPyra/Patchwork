//! Antigravity's quota, from its own `/usage` command, read the way its own dashboard reads it.
//!
//! agy splits the quota by model family and gives each family a weekly and a 5-hour window. It
//! reports what is *left* of each window, as a fraction and as a whole percent, and it names the
//! window by that: "Weekly Limit Remaining", "Five Hour Limit Remaining". The app calls the 5-hour
//! window "Session (5h)", as it does for Claude and Codex.

// Rust guideline compliant 2026-11-24

use crate::core::Error;
use serde_json::Value;

use crate::core::provider::probe_until;
use crate::core::system::time::parse_rfc3339_ms;
use crate::core::system::now_ms;
use crate::core::provider::AgentKind;
use crate::core::usage::{ProviderUsage, UsageWindow};
use super::types::SESSION_LABEL;

pub fn usage(mut out: ProviderUsage) -> Result<ProviderUsage, Error> {
    // The CLI prints one JSON object and then keeps running, so stop once that object is complete.
    let p = probe_until(
        AgentKind::Antigravity,
        &["-p", "/usage", "--output-format", "json"],
        |stdout| serde_json::from_str::<Value>(stdout.trim()).is_ok(),
    )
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
                    let left = bucket["remaining_fraction"]
                        .as_f64()
                        .map(|left| left.clamp(0.0, 1.0))?;
                    // agy shows what is left to the whole percent, so the app shows the same number
                    // it does, and what is used is the rest of that.
                    let left_percent = (left * 100.0).round();
                    Some(UsageWindow {
                        label: window_label(bucket["window"].as_str().unwrap_or_default()),
                        group: family.clone(),
                        used_percent: 100.0 - left_percent,
                        // A window nothing has used has no reset to wait for; agy names one anyway.
                        resets_at: (left_percent < 100.0)
                            .then(|| bucket["reset_time"].as_str().and_then(parse_rfc3339_ms))
                            .flatten(),
                    })
                })
        })
        .collect();
    out.windows.extend(five_hour_first(windows));
    out.plan = crate::core::provider::antigravity::tier();
    out.updated_at = Some(now_ms());
    Ok(out)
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

#[cfg(test)]
mod tests {
    use super::{five_hour_first, window_label};
    use crate::core::usage::UsageWindow;

    fn window(token: &str, group: &str) -> UsageWindow {
        UsageWindow {
            label: window_label(token),
            group: Some(group.into()),
            used_percent: 0.0,
            resets_at: None,
        }
    }

    #[test]
    fn each_family_shows_its_five_hour_window_before_its_weekly_one() {
        let shown: Vec<(String, String)> = five_hour_first(vec![
            window("weekly", "Gemini Models"),
            window("5h", "Gemini Models"),
            window("weekly", "Claude and GPT models"),
            window("5h", "Claude and GPT models"),
        ])
        .into_iter()
        .map(|w| (w.group.unwrap_or_default(), w.label))
        .collect();
        assert_eq!(
            shown,
            [
                ("Gemini Models", "Session (5h)"),
                ("Gemini Models", "Weekly"),
                ("Claude and GPT models", "Session (5h)"),
                ("Claude and GPT models", "Weekly"),
            ]
            .map(|(g, l)| (g.to_string(), l.to_string()))
        );
    }
}
