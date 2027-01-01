use std::io::{BufReader, Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::core::Error;
use crate::core::provider::{self, AgentKind, agent_command};
use crate::core::system::now_ms;
use crate::core::system::time::parse_rfc3339_ms;
use crate::core::usage::{ProviderUsage, UsageWindow};
use crate::platform::files::paths::home_dir;
use crate::platform::processes::running::{SIGKILL, signal_process_group};
use crate::providers::core::command_size;

use super::types::SESSION_LABEL;

const RECENT_FILES: usize = 30;
const TAIL_CHUNK: u64 = 256 * 1024;
const APP_SERVER_TIMEOUT: Duration = Duration::from_secs(10);
const USED_UP: f64 = 99.5;

enum LiveOutcome {
    Loaded(ProviderUsage),
    Unsupported,
    Failed(Error),
}

/// Reads Codex's usage for the profile at `home` (an added `CODEX_HOME`), or for Codex's own
/// sign-in when None.
///
/// Live limits come from `account/rateLimits/read` on Codex's app-server; when that interface is
/// unavailable, the limits Codex recorded in its own session rollouts of that profile are used.
pub fn usage_for(
    home: Option<&Path>,
    out: ProviderUsage,
    since: Option<u64>,
) -> Result<ProviderUsage, Error> {
    match live_usage(home, out.clone()) {
        LiveOutcome::Loaded(usage) => Ok(usage),
        LiveOutcome::Unsupported => rollout_usage(home, out, since),
        LiveOutcome::Failed(err) => Err(err),
    }
}

fn live_usage(home: Option<&Path>, mut out: ProviderUsage) -> LiveOutcome {
    let Ok(mut cmd) = agent_command(AgentKind::Codex) else {
        return LiveOutcome::Failed("The Codex CLI is not installed".into());
    };
    crate::providers::codex::account::apply_profile(home, &mut cmd);
    let cwd = home
        .map(Path::to_path_buf)
        .or_else(home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    cmd.arg("app-server")
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0);
    let Ok(mut child) = command_size::spawn(&mut cmd, "codex app-server") else {
        return LiveOutcome::Unsupported;
    };
    let pid = child.id();
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        signal_process_group(pid, SIGKILL);
        let _ = child.kill();
        let _ = child.wait();
        return LiveOutcome::Failed("Codex app-server stdio is unavailable".into());
    };
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "clientInfo": {
                "name": "patchwork",
                "title": "Patchwork",
                "version": crate::platform::VERSION,
            },
            "capabilities": {
                "experimentalApi": true,
            },
        },
    });
    let initialized = json!({
        "jsonrpc": "2.0",
        "method": "initialized",
        "params": {},
    });
    let read_limits = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "account/rateLimits/read",
        "params": {
            "excludeResetCreditDetails": true,
        },
    });
    let wrote = writeln!(stdin, "{init}")
        .and_then(|()| writeln!(stdin, "{initialized}"))
        .and_then(|()| writeln!(stdin, "{read_limits}"))
        .and_then(|()| stdin.flush())
        .is_ok();
    if !wrote {
        drop(stdin);
        signal_process_group(pid, SIGKILL);
        let _ = child.kill();
        let _ = child.wait();
        return LiveOutcome::Failed("Could not query Codex usage limits".into());
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in crate::platform::lossy_lines(BufReader::new(stdout)) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("method").is_none() && v["id"] == 2 {
                let _ = tx.send(v);
                break;
            }
        }
    });
    let response = rx.recv_timeout(APP_SERVER_TIMEOUT).ok();
    drop(stdin);
    signal_process_group(pid, SIGKILL);
    let _ = child.kill();
    let _ = child.wait();

    let Some(response) = response else {
        return LiveOutcome::Failed("Codex did not report usage limits in time".into());
    };
    if let Some(error) = response.get("error").filter(|e| !e.is_null()) {
        if error["code"].as_i64() == Some(-32601) {
            return LiveOutcome::Unsupported;
        }
        let message = error["message"]
            .as_str()
            .unwrap_or("Could not read Codex usage limits");
        return LiveOutcome::Failed(message.into());
    }

    let now = now_ms();
    let result = &response["result"];
    let blocked = result["ordinaryUsageAllowed"].as_bool() == Some(false)
        || result["spendControlReached"].as_bool() == Some(true);
    let mut snapshots: Vec<(&str, &Value)> = result["rateLimitsByLimitId"]
        .as_object()
        .map(|map| {
            let mut items: Vec<(&str, &Value)> = map
                .iter()
                .map(|(k, v)| (k.as_str(), v))
                .filter(|(_, v)| has_windows(v))
                .collect();
            items.sort_by_key(|(id, _)| (*id != "codex", *id));
            items
        })
        .unwrap_or_default();
    if snapshots.is_empty() && has_windows(&result["rateLimits"]) {
        let id = result["rateLimits"]["limitId"].as_str().unwrap_or("codex");
        snapshots.push((id, &result["rateLimits"]));
    }

    let multi = snapshots.len() > 1;
    for (id, snapshot) in &snapshots {
        if out.plan.is_none() {
            out.plan = snapshot_plan(snapshot);
        }
        let group = snapshot_group(id, snapshot, multi);
        out.windows.extend(parse_snapshot_windows(
            snapshot,
            group.as_deref(),
            now,
            blocked,
        ));
    }
    if out.plan.is_none() {
        out.plan = result["rateLimits"]
            .as_object()
            .and_then(|_| snapshot_plan(&result["rateLimits"]));
    }
    out.credits = credits_text(&result["rateLimits"]);
    out.billing_note = billing_note(result);
    out.updated_at = Some(now);
    LiveOutcome::Loaded(out)
}

/// What Codex reports is left of an account's credits, when it reports credits at all.
fn credits_text(rate_limits: &Value) -> Option<String> {
    let credits = &rate_limits["credits"];
    if !credits.is_object() {
        return None;
    }
    if credits["unlimited"].as_bool() == Some(true) {
        return Some("Unlimited credits".into());
    }
    if let Some(balance) = credits["balance"].as_str().filter(|b| !b.trim().is_empty()) {
        return Some(format!("Credit balance {balance}"));
    }
    (credits["hasCredits"].as_bool() == Some(false)).then(|| "No credits left".to_owned())
}

/// Codex's own notice about extra usage or a reached limit, exactly as it sends it.
fn billing_note(result: &Value) -> Option<String> {
    let upsell = &result["rateLimitUpsell"];
    let title = upsell["title"]
        .as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())?;
    Some(
        match upsell["description"]
            .as_str()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            Some(description) => format!("{title}: {description}"),
            None => title.to_owned(),
        },
    )
}

pub(crate) fn windows_from_snapshot(snapshot: &Value) -> Vec<UsageWindow> {
    if !has_windows(snapshot) {
        return Vec::new();
    }
    let id = snapshot["limitId"]
        .as_str()
        .or_else(|| snapshot["limit_id"].as_str())
        .unwrap_or("codex");
    let group = snapshot_group(id, snapshot, false);
    parse_snapshot_windows(snapshot, group.as_deref(), now_ms(), false)
}

fn has_windows(snapshot: &Value) -> bool {
    snapshot["primary"].is_object() || snapshot["secondary"].is_object()
}

fn snapshot_plan(snapshot: &Value) -> Option<String> {
    snapshot["planType"]
        .as_str()
        .or_else(|| snapshot["plan_type"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn snapshot_group(id: &str, snapshot: &Value, multi: bool) -> Option<String> {
    let named = snapshot["limitName"]
        .as_str()
        .or_else(|| snapshot["limit_name"].as_str())
        .or_else(|| snapshot["normalModelSlug"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    if named.is_some() {
        return named;
    }
    if id != "codex" && !id.is_empty() {
        return Some(id.to_string());
    }
    multi.then(|| "Codex".to_string())
}

fn parse_snapshot_windows(
    snapshot: &Value,
    group: Option<&str>,
    now: u64,
    blocked: bool,
) -> Vec<UsageWindow> {
    [("primary", SESSION_LABEL), ("secondary", "Weekly")]
        .into_iter()
        .filter_map(|(key, fallback)| {
            snapshot_window(&snapshot[key], fallback, group, now, now, blocked)
        })
        .collect()
}

fn snapshot_window(
    w: &Value,
    fallback_label: &str,
    group: Option<&str>,
    reported_at: u64,
    now: u64,
    blocked: bool,
) -> Option<UsageWindow> {
    if !w.is_object() {
        return None;
    }
    let used = w["usedPercent"]
        .as_f64()
        .or_else(|| w["used_percent"].as_f64())?;
    let minutes = w["windowDurationMins"]
        .as_u64()
        .or_else(|| w["window_minutes"].as_u64());
    let label = minutes.map_or_else(|| fallback_label.to_string(), super::window_label);
    let resets_at = w["resetsAt"]
        .as_i64()
        .or_else(|| w["resets_at"].as_i64())
        .and_then(|s| u64::try_from(s).ok())
        .filter(|&s| s > 0)
        .map(|s| if s > 1_000_000_000_000 { s } else { s * 1000 })
        .or_else(|| {
            w["resets_in_seconds"]
                .as_u64()
                .map(|s| reported_at + s * 1000)
        });
    let expired = resets_at.is_some_and(|r| r <= now);
    let effective_used = if expired { 0.0 } else { used.clamp(0.0, 100.0) };
    if blocked && effective_used < USED_UP {
        return Some(UsageWindow {
            label,
            group: group.map(String::from),
            used_percent: 0.0,
            resets_at: None,
            disabled: true,
        });
    }
    Some(UsageWindow {
        label,
        group: group.map(String::from),
        used_percent: effective_used,
        resets_at: resets_at.filter(|_| !expired),
        disabled: false,
    })
}

fn rollout_usage(
    home: Option<&Path>,
    mut out: ProviderUsage,
    since: Option<u64>,
) -> Result<ProviderUsage, Error> {
    let sessions = match home {
        Some(home) => Some(home.to_path_buf()),
        None => provider::codex::home(),
    }
    .map(|h| h.join("sessions"))
    .ok_or("Codex home not found")?;
    let mut files = provider::codex::rollout_files(&sessions);
    files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    let Some((at, limits)) = files
        .iter()
        .take(RECENT_FILES)
        .find_map(|(_, path)| latest_limits(path).filter(|(at, _)| since.is_none_or(|s| *at >= s)))
    else {
        return Ok(out);
    };
    let now = now_ms();
    out.plan = snapshot_plan(&limits);
    out.windows = [("primary", SESSION_LABEL), ("secondary", "Weekly")]
        .into_iter()
        .filter_map(|(key, fallback)| snapshot_window(&limits[key], fallback, None, at, now, false))
        .collect();
    out.updated_at = Some(at);
    Ok(out)
}

/// The identity Codex reports for its own sign-in, asked through `account/read` only when
/// `auth.json`'s metadata changed and reused otherwise, so a token refresh costs one read and
/// never looks like an account change.
///
/// Only the file's metadata is read to notice a change: Patchwork never opens `auth.json`.
pub(super) fn account() -> Option<String> {
    use crate::core::system::Locked;
    static ACCOUNT: std::sync::Mutex<Option<(String, Option<String>)>> =
        std::sync::Mutex::new(None);
    let meta = std::fs::metadata(auth_file()?).ok()?;
    let stamp = format!(
        "{}:{}",
        meta.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos(),
        meta.len()
    );
    let mut cache = ACCOUNT.locked();
    if let Some((cached_stamp, id)) = cache.as_ref()
        && *cached_stamp == stamp
    {
        return id.clone();
    }
    let read = crate::providers::codex::account::read_account(None)
        .ok()
        .map(|info| match info.auth_mode {
            Some(mode) => format!("{mode}|{}", info.identity.unwrap_or_default()),
            None => "none".to_owned(),
        });
    // A transient failure keeps the last known identity, so it never looks like a sign-out.
    let id = read.or_else(|| cache.as_ref().and_then(|(_, id)| id.clone()));
    *cache = Some((stamp, id.clone()));
    id
}

pub(super) fn account_files() -> Vec<PathBuf> {
    auth_file().into_iter().collect()
}

fn auth_file() -> Option<PathBuf> {
    provider::codex::home().map(|h| h.join("auth.json"))
}

fn latest_limits(path: &Path) -> Option<(u64, Value)> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut end = file.metadata().ok()?.len();
    let mut partial = Vec::new();
    while end > 0 {
        let start = end.saturating_sub(TAIL_CHUNK);
        let mut buf = vec![0; (end - start) as usize];
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(&mut buf).ok()?;
        buf.extend_from_slice(&partial);
        let mut lines: Vec<&[u8]> = buf.split(|&b| b == b'\n').collect();
        if start > 0 {
            partial = lines.remove(0).to_vec();
        }
        if let Some(found) = lines.iter().rev().find_map(|line| parse_limits(line)) {
            return Some(found);
        }
        end = start;
    }
    None
}

fn parse_limits(line: &[u8]) -> Option<(u64, Value)> {
    let line = std::str::from_utf8(line).ok()?;
    if !line.contains("\"rate_limits\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    let limits = &v["payload"]["rate_limits"];
    if !limits["primary"].is_object() {
        return None;
    }
    let at = v["timestamp"].as_str().and_then(parse_rfc3339_ms)?;
    Some((at, limits.clone()))
}
