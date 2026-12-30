use serde_json::Value;

use crate::core::Error;
use crate::core::provider::{AgentKind, probe};
use crate::core::system::now_ms;
use crate::core::usage::{ProviderUsage, UsageWindow};

use super::types::SESSION_LABEL;

pub(super) fn usage(mut out: ProviderUsage) -> Result<ProviderUsage, Error> {
    if crate::providers::opencode::major_version() < 2 {
        return Ok(out);
    }
    let Some(probed) = probe(
        AgentKind::OpenCode,
        &["api", "GET", "/api/experimental/usage/limits"],
    ) else {
        return Ok(out);
    };
    if !probed.success {
        if let Ok(err) = serde_json::from_str::<Value>(probed.stdout.trim())
            && let Some(msg) = err["message"]
                .as_str()
                .or_else(|| err["error"]["message"].as_str())
                .filter(|m| m.contains("OpenCode"))
        {
            return Err(msg.into());
        }
        return Ok(out);
    }
    let Ok(body) = serde_json::from_str::<Value>(probed.stdout.trim()) else {
        return Ok(out);
    };
    let Some(data) = body.get("data").filter(|d| d.is_object()) else {
        return Ok(out);
    };

    let now = now_ms();
    let go = data.get("go").filter(|g| g.is_object());
    let budgets = data["budgets"].as_array();
    let has_budgets = budgets.is_some_and(|list| {
        list.iter()
            .any(|b| b["limit"].as_f64().is_some_and(|l| l > 0.0))
    });
    let go_group = (go.is_some() && has_budgets).then(|| "OpenCode Go".to_string());
    let budget_group = (go.is_some() && has_budgets).then(|| "Workspace budgets".to_string());

    if let Some(go) = go {
        out.plan = Some("Go".into());
        for (key, label) in [
            ("rolling", SESSION_LABEL),
            ("weekly", "Weekly"),
            ("monthly", "Monthly"),
        ] {
            if let Some(window) = parse_go_meter(&go[key], label, go_group.as_deref(), now) {
                out.windows.push(window);
            }
        }
    }

    for budget in budgets.into_iter().flatten() {
        let Some(limit) = budget["limit"].as_f64().filter(|&l| l > 0.0) else {
            continue;
        };
        let spent = budget["spent"].as_f64().unwrap_or(0.0).max(0.0);
        let resets_at = epoch_ms(&budget["resetsAt"]);
        let expired = resets_at.is_some_and(|at| at <= now);
        let used_percent = if expired {
            0.0
        } else {
            ((spent / limit) * 100.0).clamp(0.0, 100.0)
        };
        let base = budget_label(budget);
        let mut label = base.clone();
        let mut index = 2usize;
        while out
            .windows
            .iter()
            .any(|w| w.group == budget_group && w.label == label)
        {
            label = format!("{base} #{index}");
            index += 1;
        }
        out.windows.push(UsageWindow {
            label,
            group: budget_group.clone(),
            used_percent,
            resets_at: resets_at.filter(|_| !expired),
            disabled: false,
        });
    }

    if out.plan.is_none() {
        out.plan = data["workspace"]["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
    }
    if !out.windows.is_empty() {
        out.updated_at = Some(now);
    }
    Ok(out)
}

fn parse_go_meter(
    meter: &Value,
    label: &str,
    group: Option<&str>,
    now: u64,
) -> Option<UsageWindow> {
    let percent = meter["percent"].as_f64()?;
    let limited = meter["limited"].as_bool() == Some(true);
    let resets_at = epoch_ms(&meter["resetsAt"]);
    let expired = resets_at.is_some_and(|at| at <= now);
    let used_percent = if expired {
        0.0
    } else if limited {
        percent.max(100.0).clamp(0.0, 100.0)
    } else {
        percent.clamp(0.0, 100.0)
    };
    Some(UsageWindow {
        label: label.into(),
        group: group.map(String::from),
        used_percent,
        resets_at: resets_at.filter(|_| !expired),
        disabled: false,
    })
}

fn epoch_ms(value: &Value) -> Option<u64> {
    let raw = value
        .as_u64()
        .or_else(|| value.as_f64().filter(|&v| v > 0.0).map(|v| v as u64))?;
    (raw > 0).then_some(if raw > 1_000_000_000_000 {
        raw
    } else {
        raw * 1000
    })
}

fn budget_label(budget: &Value) -> String {
    let models: Vec<&str> = budget["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().or_else(|| m["modelID"].as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !models.is_empty() {
        return match models.as_slice() {
            [one] => format!("Budget · {one}"),
            [first, rest @ ..] => format!("Budget · {first} +{}", rest.len()),
            [] => "Budget".into(),
        };
    }
    let vendors: Vec<&str> = budget["vendors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if !vendors.is_empty() {
        return match vendors.as_slice() {
            [one] => format!("Budget · {one}"),
            [first, rest @ ..] => format!("Budget · {first} +{}", rest.len()),
            [] => "Budget".into(),
        };
    }
    if budget["shared"].as_bool() == Some(true) {
        "Shared budget".into()
    } else {
        "Budget".into()
    }
}
