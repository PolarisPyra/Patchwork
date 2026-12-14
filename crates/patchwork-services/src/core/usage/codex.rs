//! Codex subscription limits. Codex records its latest rate limits in each
//! session's rollout file (`token_count` events), so the newest one is used.

use crate::core::Error;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

use crate::core::provider;
use crate::core::system::time::parse_rfc3339_ms;
use crate::core::system::now_ms;
use crate::core::usage::{UsageWindow, ProviderUsage};

/// How many of the most recently modified rollout files are searched.
const RECENT_FILES: usize = 30;

/// Bytes read per step back from the end of a rollout; rollouts can be hundreds of MB.
const TAIL_CHUNK: u64 = 256 * 1024;

pub fn usage(mut out: ProviderUsage, since: Option<u64>) -> Result<ProviderUsage, Error> {
    let sessions = provider::codex::home()
        .map(|h| h.join("sessions"))
        .ok_or("Codex home not found")?;
    let since = since.max(signed_in_at());
    let mut files = provider::codex::rollout_files(&sessions);
    files.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    let Some((at, limits)) = files
        .iter()
        .take(RECENT_FILES)
        .find_map(|(_, path)| latest_limits(path).filter(|(at, _)| since.is_none_or(|s| *at >= s)))
    else {
        out.plan = claims().and_then(|c| {
            c["https://api.openai.com/auth"]["chatgpt_plan_type"]
                .as_str()
                .map(String::from)
        });
        return Ok(out);
    };
    out.plan = limits["plan_type"].as_str().map(String::from);
    out.windows = ["primary", "secondary"]
        .iter()
        .filter_map(|key| window(&limits[*key], at))
        .collect();
    out.updated_at = Some(at);
    Ok(out)
}

/// The account Codex is signed in to, from its `auth.json`.
pub(super) fn account() -> Option<String> {
    auth()?["tokens"]["account_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// When the account Codex is signed in to logged in, in ms, from its ID token's `auth_time`.
fn signed_in_at() -> Option<u64> {
    claims()?["auth_time"].as_u64().map(|s| s * 1000)
}

/// What Codex's ID token says of the account signed in.
fn claims() -> Option<Value> {
    let auth = auth()?;
    let payload = auth["tokens"]["id_token"].as_str()?.split('.').nth(1)?;
    let claims = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&claims).ok()
}

fn auth() -> Option<Value> {
    let text = std::fs::read_to_string(auth_file()?).ok()?;
    serde_json::from_str(&text).ok()
}

/// The file Codex keeps its sign-in in.
pub(super) fn account_files() -> Vec<PathBuf> {
    auth_file().into_iter().collect()
}

fn auth_file() -> Option<PathBuf> {
    provider::codex::home().map(|h| h.join("auth.json"))
}

/// The last `rate_limits` with a primary window in one rollout file, with its timestamp.
/// Reads backwards from the end in chunks, so a long rollout is never loaded whole.
fn latest_limits(path: &Path) -> Option<(u64, Value)> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut end = file.metadata().ok()?.len();
    // The unfinished line at the start of what has been read so far.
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

/// One window; a window whose reset time has passed is shown as unused.
fn window(w: &Value, reported_at: u64) -> Option<UsageWindow> {
    let used = w["used_percent"].as_f64()?;
    let minutes = w["window_minutes"].as_u64()?;
    let resets_at = w["resets_at"].as_u64().map(|s| s * 1000).or_else(|| {
        w["resets_in_seconds"]
            .as_u64()
            .map(|s| reported_at + s * 1000)
    });
    let expired = resets_at.is_some_and(|r| r <= now_ms());
    Some(UsageWindow {
        label: super::window_label(minutes),
        group: None,
        used_percent: if expired { 0.0 } else { used },
        resets_at: resets_at.filter(|_| !expired),
    })
}
