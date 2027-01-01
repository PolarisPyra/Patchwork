//! One cached `agy acp` session probe for sign-in, plan tier, and default model.

use std::collections::HashMap;
use std::io::{BufReader, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use crate::providers::core::{
    AgentStatus, ModelOption, PROBE_TIMEOUT, cli_info, command_size, probe_command,
};
use crate::platform::Locked;
use crate::platform::files::paths::home_dir;
use crate::platform::processes::running::{SIGKILL, signal_process_group};
use serde_json::{Value, json};

use crate::providers::antigravity::cli::{
    MIN_VERSION, agy_acp_command, agy_profile_command, antigravity_bin, is_older_than_minimum,
    profile_gemini_dir,
};
use crate::providers::antigravity::models::parse_acp_models;

const ACP_PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const PROBE_CACHE_TTL: Duration = Duration::from_secs(60);
const PROBE_FAILED_TTL: Duration = Duration::from_secs(5);
const AUTH_REQUIRED_CODE: i64 = -32000;
const PROBE_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Whether an `agy acp` error means the user has to sign in.
#[must_use]
pub fn auth_required(code: Option<i64>, message: &str) -> bool {
    let lower = message.to_lowercase();
    code == Some(AUTH_REQUIRED_CODE)
        || lower.contains("authentication")
        || lower.contains("no browser is available")
}

/// ACP `clientInfo` for `initialize`: always identifies honestly as Patchwork.
#[must_use]
pub fn client_info() -> Value {
    json!({
        "name": "patchwork",
        "title": "Patchwork",
        "version": crate::platform::VERSION,
    })
}

/// Outcome of a one-shot ACP probe (`initialize` + `session/new`).
#[derive(Debug, Clone)]
pub(crate) enum AcpProbe {
    SignedIn {
        tier: Option<String>,
        default_model: Option<String>,
        default_effort: Option<String>,
        models: Vec<ModelOption>,
    },
    AuthRequired,
    Unavailable(String),
}

/// Each probe, by the added account's profile folder (None for the user's own sign-in).
type ProbeCache = Mutex<HashMap<Option<PathBuf>, (Instant, AcpProbe)>>;

fn probe_cache() -> &'static ProbeCache {
    static CACHE: OnceLock<ProbeCache> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// Drops every cached ACP probe and identity so the next status or model read asks `agy` fresh.
pub(crate) fn invalidate_probe_cache() {
    probe_cache().locked().clear();
    identity_cache().locked().clear();
}

/// Checks Antigravity sign-in state and tier via `agy acp` (`initialize` + `session/new`).
pub fn auth(status: &mut AgentStatus) {
    if antigravity_bin().is_none() {
        status.signed_in = false;
        status.detail = "Antigravity CLI is not installed".into();
        return;
    }
    match probe_acp_cached() {
        AcpProbe::SignedIn { tier, .. } => {
            status.signed_in = true;
            status.detail = match tier {
                Some(name) if !name.is_empty() => format!("Signed in via ACP · {name}"),
                _ => "Signed in via Antigravity ACP".into(),
            };
        }
        AcpProbe::AuthRequired => {
            status.signed_in = false;
            status.detail = "Sign in with Google to use Antigravity".into();
        }
        AcpProbe::Unavailable(reason) => {
            status.signed_in = false;
            status.detail = reason;
        }
    }
}

/// Whether `agy acp` last reported a signed-in session.
///
/// Background reads that run plain `agy` ask this first: signed out or offline, plain `agy`
/// starts its own Google sign-in and opens the default browser.
#[must_use]
pub(crate) fn signed_in() -> bool {
    matches!(probe_acp_cached(), AcpProbe::SignedIn { .. })
}

/// Whether the added account's profile in `profile` is signed in to Antigravity.
#[must_use]
pub fn profile_signed_in(profile: &Path) -> bool {
    matches!(probe_acp_in(Some(profile)), AcpProbe::SignedIn { .. })
}

/// The signed-in Antigravity plan tier (e.g. "Google AI Pro"), from the cached ACP probe.
#[must_use]
pub fn tier() -> Option<String> {
    match probe_acp_cached() {
        AcpProbe::SignedIn { tier, .. } => tier.filter(|s| !s.is_empty()),
        AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => None,
    }
}

/// The plan tier of the added account in `profile`, from its cached ACP probe.
#[must_use]
pub fn tier_in(profile: &Path) -> Option<String> {
    match probe_acp_in(Some(profile)) {
        AcpProbe::SignedIn { tier, .. } => tier.filter(|s| !s.is_empty()),
        AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => None,
    }
}

/// How long the label `agy login --status` printed is reused.
const IDENTITY_TTL: Duration = Duration::from_secs(5 * 60);

/// The cached label `agy login --status` last printed, and when, by profile folder (None for the
/// user's own sign-in).
type IdentityCache = Mutex<HashMap<Option<PathBuf>, (Instant, Option<String>)>>;

fn identity_cache() -> &'static IdentityCache {
    static CACHE: OnceLock<IdentityCache> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// The account label `agy login --status` prints, such as the signed-in Google email.
///
/// This is the CLI's documented read-only status command. Patchwork reads no keyring entry or
/// credential file for it.
#[must_use]
pub fn identity() -> Option<String> {
    identity_for(None)
}

/// The account label `agy login --status` prints for the added account in `profile`.
#[must_use]
pub fn identity_in(profile: &Path) -> Option<String> {
    identity_for(Some(profile))
}

fn identity_for(profile: Option<&Path>) -> Option<String> {
    let key = profile.map(Path::to_path_buf);
    {
        let cache = identity_cache().locked();
        if let Some((at, identity)) = cache.get(&key)
            && at.elapsed() < IDENTITY_TTL
        {
            return identity.clone();
        }
    }
    let identity = read_identity(profile);
    identity_cache()
        .locked()
        .insert(key, (Instant::now(), identity.clone()));
    identity
}

fn read_identity(profile: Option<&Path>) -> Option<String> {
    let cmd = agy_profile_command(profile).ok()?;
    let probe = probe_command(cmd, &["login", "--status"], PROBE_TIMEOUT, |_| false)?;
    let text = format!("{}\n{}", probe.stdout, probe.stderr);
    let line = text
        .lines()
        .find(|line| line.trim_start().starts_with("Signed in as "))?
        .trim();
    let email = line
        .strip_prefix("Signed in as ")?
        .split_whitespace()
        .next()?
        .trim_end_matches([',', '.', ')', '(']);
    (!email.is_empty()).then(|| email.to_owned())
}

/// The CLI's default base model, as reported by `agy acp`.
#[must_use]
pub fn configured_model() -> Option<String> {
    match probe_acp_cached() {
        AcpProbe::SignedIn { default_model, .. } => default_model,
        AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => None,
    }
}

/// The model and thinking level agy picks itself, from its last probe however old.
#[must_use]
pub fn known_defaults() -> Option<(String, Option<String>)> {
    match probe_cache().locked().get(&None) {
        Some((
            _,
            AcpProbe::SignedIn {
                default_model: Some(model),
                default_effort,
                ..
            },
        )) => Some((model.clone(), default_effort.clone())),
        _ => None,
    }
}

pub(crate) fn probe_acp_cached() -> AcpProbe {
    probe_acp_in(None)
}

/// The cached probe of `agy acp` for an added account's profile, or for the user's own sign-in
/// when None.
pub(crate) fn probe_acp_in(profile: Option<&Path>) -> AcpProbe {
    static RUNNING: Mutex<()> = Mutex::new(());
    let key = profile.map(Path::to_path_buf);
    let cached = || {
        let cache = probe_cache().locked();
        cache.get(&key).and_then(|(at, probe)| {
            let ttl = match probe {
                AcpProbe::AuthRequired | AcpProbe::Unavailable(_) => PROBE_FAILED_TTL,
                AcpProbe::SignedIn { .. } => PROBE_CACHE_TTL,
            };
            (at.elapsed() < ttl).then(|| probe.clone())
        })
    };
    if let Some(probe) = cached() {
        return probe;
    }
    let _running = RUNNING.locked();
    if let Some(probe) = cached() {
        return probe;
    }
    let fresh = run_acp_probe(profile);
    probe_cache()
        .locked()
        .insert(key, (Instant::now(), fresh.clone()));
    fresh
}

fn run_acp_probe(profile: Option<&Path>) -> AcpProbe {
    let Ok(mut cmd) = agy_acp_command(profile) else {
        return AcpProbe::Unavailable("Antigravity CLI is not installed".into());
    };
    if let Some(path) = antigravity_bin() {
        let version = cli_info::version(&path);
        if is_older_than_minimum(&version) {
            return AcpProbe::Unavailable(format!(
                "Antigravity CLI {version} is too old. Run `agy update` to get {MIN_VERSION} \
                 or newer."
            ));
        }
    }
    let cwd = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let mut args: Vec<String> = ["acp", "--stdio"].map(String::from).into();
    if let Some(profile) = profile {
        args.push(format!(
            "--gemini-dir={}",
            profile_gemini_dir(profile).display()
        ));
    }
    cmd.args(&args)
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    cmd.process_group(0);
    let Ok(mut child) = command_size::spawn(&mut cmd, "agy acp") else {
        return AcpProbe::Unavailable("Could not start Antigravity ACP server".into());
    };
    let pid = child.id();
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        signal_process_group(pid, SIGKILL);
        let _ = child.kill();
        let _ = child.wait();
        return AcpProbe::Unavailable("Antigravity ACP stdio is unavailable".into());
    };
    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientInfo": client_info(),
            "clientCapabilities": {
                "fs": {"readTextFile": false, "writeTextFile": false},
                "terminal": false,
            },
        },
    });
    let session = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "session/new",
        "params": {
            "cwd": cwd.to_string_lossy(),
            "mcpServers": [],
        },
    });
    let wrote = writeln!(stdin, "{init}")
        .and_then(|()| writeln!(stdin, "{session}"))
        .and_then(|()| stdin.flush())
        .is_ok();
    if !wrote {
        signal_process_group(pid, SIGKILL);
        let _ = child.kill();
        let _ = child.wait();
        return AcpProbe::Unavailable("Could not write to Antigravity ACP server".into());
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in crate::platform::lossy_lines(BufReader::new(stdout)) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if v.get("method").is_none() && (v["id"] == 2 || v["id"] == 3) {
                let _ = tx.send(v);
            }
        }
    });
    let response = rx.recv_timeout(ACP_PROBE_TIMEOUT).ok();
    if let Some(id) = response
        .as_ref()
        .and_then(|r| r["result"]["sessionId"].as_str())
    {
        let close = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "session/close",
            "params": {"sessionId": id},
        });
        if writeln!(stdin, "{close}")
            .and_then(|()| stdin.flush())
            .is_ok()
        {
            let _ = rx.recv_timeout(PROBE_CLOSE_TIMEOUT);
        }
    }
    drop(stdin);
    signal_process_group(pid, SIGKILL);
    let _ = child.kill();
    let _ = child.wait();

    let Some(response) = response else {
        return AcpProbe::Unavailable("Antigravity ACP server did not respond in time".into());
    };
    if let Some(error) = response.get("error").filter(|e| !e.is_null()) {
        let message = error["message"]
            .as_str()
            .unwrap_or("Authentication required");
        if auth_required(error["code"].as_i64(), message) {
            return AcpProbe::AuthRequired;
        }
        return AcpProbe::Unavailable(message.into());
    }
    let result = &response["result"];
    let tier = result["_meta"]["antigravity"]["tier"]["name"]
        .as_str()
        .map(String::from);
    let (default_model, models) = parse_acp_models(result);
    let default_effort = result["configOptions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|opt| {
            opt["category"].as_str() == Some("thought_level")
                || matches!(
                    opt["id"].as_str(),
                    Some("thought_level" | "reasoning_effort" | "effort")
                )
        })
        .and_then(|opt| opt["currentValue"].as_str())
        .filter(|v| !v.is_empty())
        .map(String::from);
    AcpProbe::SignedIn {
        tier,
        default_model,
        default_effort,
        models,
    }
}
