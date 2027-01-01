//! Where Claude Code keeps its settings and login, and the models it offers.

use std::path::{Path, PathBuf};

use crate::providers::core::{
    AgentStatus, ModelOption, PROBE_TIMEOUT, Probe, command_at, probe_command,
};
use crate::platform::files::paths::home_dir;
use serde_json::Value;

/// `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
#[must_use]
pub fn home() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".claude")))
}

/// The config folder of an added Claude account, or Claude Code's own when None.
#[must_use]
pub fn home_in(dir: Option<&Path>) -> Option<PathBuf> {
    match dir {
        Some(dir) => Some(dir.to_path_buf()),
        None => home(),
    }
}

/// Claude Code's settings file: `.claude.json` in `CLAUDE_CONFIG_DIR`, or in the home folder.
#[must_use]
pub fn settings_file() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) => PathBuf::from(dir).join(".claude.json"),
        None => home_dir().unwrap_or_default().join(".claude.json"),
    }
}

/// The `.claude.json` of the config folder `dir`, or Claude Code's own when None.
///
/// A folder given as `CLAUDE_CONFIG_DIR` keeps its settings there, so each added account reads
/// only its own folder.
#[must_use]
pub fn settings_file_in(dir: Option<&Path>) -> PathBuf {
    match dir {
        Some(dir) => dir.join(".claude.json"),
        None => settings_file(),
    }
}

/// The environment keys Claude Code reads a sign-in from, which a profile's own status ignores.
const SIGN_IN_ENV: [&str; 7] = [
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

/// What Claude Code reports about the sign-in in the config folder `dir`, or its own when None.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaudeAuthStatus {
    pub logged_in: bool,
    /// `claude.ai`, `api_key`, `oauth_token`, `third_party` or `none`, as the CLI reports it.
    pub auth_method: Option<String>,
    /// When a stored login is expected to end, as the CLI reports it.
    pub login_expires_at: Option<String>,
    /// The config folder the CLI reports using.
    pub config_directory: Option<String>,
    /// The account email the CLI reports, when it reports one.
    pub email: Option<String>,
    /// The subscription plan the CLI reports, when it reports one.
    pub plan: Option<String>,
}

/// Runs `claude auth status` in the config folder `dir`, or Claude Code's own when None.
///
/// The command is the CLI's documented read-only status check. Patchwork reads no token file.
#[must_use]
pub fn auth_status_probe(dir: Option<&Path>) -> Option<Probe> {
    let bin = crate::providers::claude::cli::binary()?;
    let mut cmd = command_at(&bin);
    cmd.env("CLAUDE_CODE_ENTRYPOINT", entrypoint());
    if let Some(dir) = dir {
        cmd.env("CLAUDE_CONFIG_DIR", dir);
        for key in SIGN_IN_ENV {
            cmd.env_remove(key);
        }
    }
    probe_command(cmd, &["auth", "status"], PROBE_TIMEOUT, |_| false)
}

/// The sign-in status Claude Code reports for the config folder `dir`, or its own when None.
#[must_use]
pub fn auth_status(dir: Option<&Path>) -> ClaudeAuthStatus {
    let Some(probe) = auth_status_probe(dir) else {
        return ClaudeAuthStatus::default();
    };
    let json: Option<Value> = serde_json::from_str(probe.stdout.trim()).ok();
    let Some(json) = json else {
        return ClaudeAuthStatus::default();
    };
    ClaudeAuthStatus {
        logged_in: json["loggedIn"].as_bool().unwrap_or(false),
        auth_method: json["authMethod"].as_str().map(str::to_owned),
        login_expires_at: json["loginExpiresAt"].as_str().map(str::to_owned),
        config_directory: json["configDirectory"].as_str().map(str::to_owned),
        email: json["email"].as_str().map(str::to_owned),
        plan: json["subscriptionType"].as_str().map(str::to_owned),
    }
}

/// Signs Claude Code out of the config folder `dir`, or of its own folder when None, through
/// `claude auth logout`.
///
/// # Errors
///
/// Returns an error when Claude Code is not installed or refuses to sign out.
pub fn sign_out(dir: Option<&Path>) -> Result<(), crate::platform::Error> {
    let bin = crate::providers::claude::cli::binary().ok_or("Claude Code is not installed")?;
    let mut cmd = command_at(&bin);
    cmd.env("CLAUDE_CODE_ENTRYPOINT", entrypoint());
    if let Some(dir) = dir {
        cmd.env("CLAUDE_CONFIG_DIR", dir);
        for key in SIGN_IN_ENV {
            cmd.env_remove(key);
        }
    }
    let probe = probe_command(cmd, &["auth", "logout"], PROBE_TIMEOUT, |_| false)
        .ok_or("Claude Code did not answer `claude auth logout`")?;
    if probe.success {
        Ok(())
    } else {
        let said = probe.stderr.trim();
        Err(if said.is_empty() {
            "Claude Code could not sign out".into()
        } else {
            format!("Claude Code could not sign out: {said}").into()
        })
    }
}

/// The account metadata Claude Code keeps in its config folder's `.claude.json`.
///
/// This holds identity facts only: the account's UUID, its email and organization. Patchwork
/// never reads `.credentials.json` here, nor stores any token.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClaudeIdentity {
    pub account_id: Option<String>,
    pub email: Option<String>,
    pub organization: Option<String>,
    /// `personal`, `business` or `enterprise` when Claude Code names the organization's kind.
    pub organization_kind: Option<String>,
}

/// Reads the identity metadata in the config folder `dir`, or Claude Code's own when None.
#[must_use]
pub fn identity(dir: Option<&Path>) -> ClaudeIdentity {
    let Some(config) = std::fs::read_to_string(settings_file_in(dir))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return ClaudeIdentity::default();
    };
    let account = &config["oauthAccount"];
    let text = |key: &str| {
        account[key]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    ClaudeIdentity {
        account_id: text("accountUuid"),
        email: text("emailAddress"),
        organization: text("organizationName"),
        organization_kind: text("organizationType").or_else(|| text("accountType")),
    }
}

/// Claude Code's stored MCP OAuth entries, for the MCP bridge's "already signed in" mark only.
///
/// Account management never calls this, and never reads Claude Code's credential store. The
/// subscription login (`claudeAiOauth`) is removed as soon as the JSON is read, so no caller can
/// see or keep a subscription token from here.
#[must_use]
pub fn credentials() -> Option<Value> {
    let file = home().and_then(|h| std::fs::read_to_string(h.join(".credentials.json")).ok());
    let raw = file.or_else(|| {
        if !cfg!(target_os = "macos") {
            return None;
        }
        let out = crate::platform::host_command("security")
            .args([
                "find-generic-password",
                "-s",
                "Claude Code-credentials",
                "-w",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    })?;
    let mut value: Value = serde_json::from_str(raw.trim()).ok()?;
    if let Some(map) = value.as_object_mut() {
        map.remove("claudeAiOauth");
    }
    Some(value)
}

/// Whether `credentials` hold Claude Code's sign-in to the MCP server `name` at `url`.
#[must_use]
pub fn mcp_signed_in(credentials: &Value, name: &str, url: &str) -> bool {
    credentials["mcpOAuth"]
        .as_object()
        .into_iter()
        .flat_map(|entries| entries.values())
        .any(|e| {
            e["serverName"] == name
                && e["serverUrl"] == url
                && e["accessToken"].as_str().is_some_and(|t| !t.is_empty())
        })
}

/// Checks Claude Code sign-in state via `claude auth status`.
pub fn auth(status: &mut AgentStatus) {
    let json = crate::providers::claude::cli::binary()
        .and_then(|bin| {
            let mut cmd = command_at(&bin);
            cmd.env("CLAUDE_CODE_ENTRYPOINT", entrypoint());
            probe_command(cmd, &["auth", "status"], PROBE_TIMEOUT, |_| false)
        })
        .and_then(|p| serde_json::from_str::<Value>(p.stdout.trim()).ok());
    let logged_in = json
        .as_ref()
        .and_then(|v| v["loggedIn"].as_bool())
        .unwrap_or(false);
    if logged_in {
        let method = json
            .as_ref()
            .and_then(|v| v["authMethod"].as_str())
            .unwrap_or("claude.ai");
        status.signed_in = true;
        status.detail = format!("Signed in with {method}");
    } else {
        status.detail = "Not signed in — run `claude` to log in".into();
    }
}

/// Has Claude Code refresh its stored sign-in, which `claude auth status` does once it expired.
pub fn refresh_sign_in() {
    if let Some(bin) = crate::providers::claude::cli::binary() {
        let mut cmd = command_at(&bin);
        cmd.env("CLAUDE_CODE_ENTRYPOINT", entrypoint());
        drop(probe_command(
            cmd,
            &["auth", "status"],
            PROBE_TIMEOUT,
            |_| false,
        ));
    }
}

/// Read only model settings, without launching an inference request.
#[must_use]
pub fn configured_model() -> Option<String> {
    if let Ok(model) = std::env::var("ANTHROPIC_MODEL")
        && !model.trim().is_empty()
    {
        return Some(model);
    }
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(home()?.join("settings.json")).ok()?).ok()?;
    Some(settings.get("model")?.as_str()?.to_owned())
}

/// The `CLAUDE_CODE_ENTRYPOINT` for the Claude processes Patchwork runs.
///
/// Defaults to `patchwork` unless Claude's `settings.json` `env` sets one.
#[must_use]
pub fn entrypoint() -> String {
    home()
        .and_then(|home| std::fs::read_to_string(home.join("settings.json")).ok())
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|settings| {
            Some(
                settings["env"]["CLAUDE_CODE_ENTRYPOINT"]
                    .as_str()?
                    .to_owned(),
            )
        })
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "patchwork".to_owned())
}

/// Current Claude models from the catalog the CLI caches.
#[must_use]
pub fn models() -> Vec<ModelOption> {
    crate::providers::claude::cli::models()
        .into_iter()
        .map(|model| ModelOption {
            id: Some(model.id),
            label: model.name,
            default_model: None,
            is_legacy: model.legacy,
            efforts: Some(model.efforts),
            context_window: model.context_window,
            needs_cli: None,
        })
        .collect()
}
