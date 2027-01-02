//! Native MCP servers configured across every CLI agent provider Patchwork supports.
//!
//! Each provider adapter reads that CLI's own user and project configuration files using its
//! native schema without modifying them. Patchwork starts an approved external server only
//! briefly to list its tools and caches the result per server identity so opening Settings stays
//! fast and non-blocking.
//!
//! Trust boundaries: project-scoped configs come from repositories and are never auto-probed
//! until approved by a user-owned trust record (Claude Code's project approval list, Codex's
//! `trust_level = "trusted"`, or Grok's `~/.grok/trusted_folders.toml`). For providers without
//! a separate user-side project trust ledger, project-scoped entries are displayed as unapproved
//! rather than executed automatically.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::Serialize;
use serde_json::Value;

use super::providers::{
    CLI_PROVIDERS, ProviderMcpCapabilities, SessionRelayMode, capabilities,
    opencode_project_config_files, strip_jsonc, user_config_file,
};
use crate::core::Error;
use crate::core::mcp::{self, McpServer, ToolInfo};
use crate::core::projects::Project;
use crate::core::provider::AgentKind;
use crate::core::system::Locked;

/// Tool lists that were read, kept across runs so opening the settings starts nothing.
const CACHE_FILE: &str = "mcp-cli-tools.json";

/// Each server's tools by the hash of its config: None while they are being read.
type Listings = HashMap<String, Option<Result<Vec<ToolInfo>, Error>>>;
static TOOLS: OnceLock<Mutex<Listings>> = OnceLock::new();

/// One CLI's servers, its primary user config file, and its declared MCP capabilities.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliGroup {
    pub agent: AgentKind,
    pub file: String,
    pub capabilities: ProviderMcpCapabilities,
    pub servers: Vec<CliServer>,
}

/// A server as the settings show it. Environment and header values stay out, since they may
/// hold secrets; only their names are shown.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliServer {
    /// Its identity (see `mcp::identity`), which names it for a refresh, and puts it on the
    /// same card as Patchwork's or another CLI's copy of it.
    pub key: String,
    pub name: String,
    /// `user`, `project`, `local` (Claude Code's own setting for one project), or `plugin` (a
    /// Claude Code plugin's).
    pub scope: &'static str,
    /// The Patchwork project a project or local server belongs to.
    pub project: Option<String>,
    /// The file it is defined in.
    pub file: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub env: Vec<String>,
    /// `off`, `unapproved` (a project's server the CLI has not approved), `listing`, `ready`,
    /// `signin` (the server wants the CLI's own sign-in), or `error`.
    pub status: &'static str,
    /// Its turns in Patchwork use Patchwork's copy of it, through the relay.
    pub relayed: bool,
    /// The CLI holds its own sign-in to it.
    pub signed_in: bool,
    pub tools: Vec<ToolInfo>,
    pub error: Option<String>,
}

/// One server read from a CLI's config.
pub(super) struct Found {
    pub(super) name: String,
    pub(super) scope: &'static str,
    pub(super) project: Option<String>,
    file: PathBuf,
    pub(super) server: McpServer,
    /// The CLI would run it and a user-owned trust record approves it: always for user/local/plugin
    /// servers, and for project servers only when approved in user-owned settings.
    pub(super) approved: bool,
    /// The CLI holds its own sign-in to it.
    signed_in: bool,
}

#[must_use]
pub fn list(projects: &[Project]) -> Vec<CliGroup> {
    let shared = mcp::shared_servers();
    let ours = crate::core::mcp::client::read_config().mcp_servers;
    CLI_PROVIDERS
        .into_iter()
        .filter_map(|agent| {
            let file = user_config_file(agent)?;
            let found = servers_for(agent, projects, true);
            // Include providers that have configured servers, an existing config file, or an
            // installed CLI binary.
            let installed = crate::core::provider::agent_binary(agent).is_ok();
            let include = !found.is_empty() || file.is_file() || installed;
            include.then(|| CliGroup {
                agent,
                file: file.display().to_string(),
                capabilities: capabilities(agent),
                servers: found
                    .into_iter()
                    .map(|f| view(agent, f, &shared, &ours))
                    .collect(),
            })
        })
        .collect()
}

/// Reads the tools of the server with this key again.
pub fn refresh(key: &str, projects: &[Project]) {
    cache().remove(key);
    for agent in CLI_PROVIDERS {
        for found in servers_for(agent, projects, false)
            .into_iter()
            .filter(|f| mcp::identity(&f.server) == key)
        {
            view(agent, found, &[], &BTreeMap::new());
        }
    }
}

/// Adds the server with this key to Patchwork's own, under its name, for API and relayed turns.
///
/// # Errors
///
/// Returns an error when the server is no longer in the CLI's config, the CLI has not approved it
/// for the project, Patchwork already has a server of that name, or saving it fails.
pub fn enable(key: &str, projects: &[Project]) -> Result<(), Error> {
    let found = all(projects)
        .into_iter()
        .find(|f| mcp::identity(&f.server) == key)
        .ok_or("That server is no longer in the CLI's config")?;
    if !found.approved {
        return Err("This project's server has not been approved".into());
    }
    if mcp::list().iter().any(|s| s.name == found.name) {
        return Err(format!("Patchwork already has a server named {}", found.name).into());
    }
    mcp::save(
        &found.name,
        None,
        McpServer {
            disabled: false,
            ..found.server
        },
    )
}

/// Whether `path` is a config file a server was read from, which the settings may open.
#[must_use]
pub fn is_config_file(path: &Path, projects: &[Project]) -> bool {
    (path.parent() == Some(mcp::dir().as_path()) && path.extension().is_some_and(|e| e == "json"))
        || CLI_PROVIDERS
            .into_iter()
            .filter_map(user_config_file)
            .any(|file| file == path)
        || all(projects).iter().any(|f| f.file == path)
}

/// Reads all native MCP servers configured for `agent`.
pub(super) fn servers_for(
    agent: AgentKind,
    projects: &[Project],
    check_sign_in: bool,
) -> Vec<Found> {
    let Some(file) = user_config_file(agent) else {
        return Vec::new();
    };
    match agent {
        AgentKind::Claude => claude_servers(&file, projects, check_sign_in),
        AgentKind::Codex => codex_servers(&file, projects, check_sign_in),
        AgentKind::Antigravity => antigravity_servers(&file),
        AgentKind::Grok => grok_servers(&file, projects),
        AgentKind::OpenCode => opencode_servers(&file, projects, check_sign_in),
        AgentKind::Qwen => qwen_servers(&file, projects),
        AgentKind::Kimi => kimi_servers(&file, projects),
        AgentKind::Auggie => auggie_servers(&file, projects),
        AgentKind::Api => Vec::new(),
    }
}

/// Effective native servers for `agent` in workspace `root`, resolved with deterministic
/// precedence (`local` > `project` > `user` > `plugin`), keeping only approved entries.
pub(super) fn effective_servers(agent: AgentKind, root: &str) -> BTreeMap<String, Found> {
    let project = (!root.is_empty()).then(|| Project {
        id: String::new(),
        name: String::new(),
        path: root.to_string(),
        pinned: false,
        archived_at: None,
    });
    let projects = project.as_slice();
    let precedence = |scope: &str| match scope {
        "plugin" => 0u8,
        "user" => 1,
        "project" => 2,
        _ => 3, // local
    };
    let mut resolved: BTreeMap<String, Found> = BTreeMap::new();
    for found in servers_for(agent, projects, false) {
        if !found.approved {
            continue;
        }
        let replace = resolved
            .get(&found.name)
            .is_none_or(|prev| precedence(found.scope) >= precedence(prev.scope));
        if replace {
            resolved.insert(found.name.clone(), found);
        }
    }
    resolved
}

fn all(projects: &[Project]) -> Vec<Found> {
    let mut found = Vec::new();
    for agent in CLI_PROVIDERS {
        found.extend(servers_for(agent, projects, false));
    }
    found
}

fn cache() -> std::sync::MutexGuard<'static, Listings> {
    TOOLS
        .get_or_init(|| {
            let saved: HashMap<String, Vec<ToolInfo>> = std::fs::read_to_string(cache_file())
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default();
            Mutex::new(saved.into_iter().map(|(k, v)| (k, Some(Ok(v)))).collect())
        })
        .locked()
}

fn cache_file() -> PathBuf {
    crate::core::system::dirs().cache.join(CACHE_FILE)
}

/// Saves the tool lists that were read; failures are not kept, so they are tried again.
fn save_cache(tools: &Listings) {
    let ok: HashMap<&String, &Vec<ToolInfo>> = tools
        .iter()
        .filter_map(|(k, v)| match v {
            Some(Ok(list)) => Some((k, list)),
            _ => None,
        })
        .collect();
    if let Ok(text) = serde_json::to_string(&ok)
        && let Err(e) = crate::core::system::files::paths::write_private(&cache_file(), &text)
    {
        log::warn!(error:% = e; "could not keep the MCP servers found: {{error}}");
    }
}

/// The view of a server, starting to read its tools if they are not known yet.
///
/// `ours` are Patchwork's servers: an entry Patchwork wrote for one of them goes on that server's
/// card, and is not started to list its tools, which Patchwork's own copy lists.
fn view(
    agent: AgentKind,
    found: Found,
    shared: &[(String, McpServer)],
    ours: &BTreeMap<String, McpServer>,
) -> CliServer {
    let own = super::launch::patchwork_server(&found.name, &found.server, ours);
    let redirects_native = capabilities(agent).session_relay == SessionRelayMode::CliFlags;
    let relayed = redirects_native
        && !found.server.disabled
        && found.approved
        && mcp::relay_file().is_some()
        && shared.iter().any(|(name, s)| match own {
            Some((own, _)) => own == name,
            None => mcp::same_server(&found.server, s),
        });
    let key = own.map_or_else(
        || mcp::identity(&found.server),
        |(name, server)| mcp::identity(&crate::core::mcp::client::resolved(name, server)),
    );
    let state = if found.server.disabled || !found.approved {
        None
    } else if own.is_some() {
        Some(Some(Ok(Vec::new())))
    } else {
        let mut tools = cache();
        let state = tools.get(&key).cloned();
        if state.is_none() {
            tools.insert(key.clone(), None);
            let (key, server) = (key.clone(), found.server.clone());
            std::thread::spawn(move || {
                let result = mcp::probe(&server);
                let mut tools = cache();
                tools.insert(key, Some(result));
                save_cache(&tools);
            });
        }
        Some(state.flatten())
    };
    let (status, tools, error) = match state {
        None if !found.approved => ("unapproved", Vec::new(), None),
        None => ("off", Vec::new(), None),
        Some(None) => ("listing", Vec::new(), None),
        Some(Some(Ok(tools))) => ("ready", tools, None),
        Some(Some(Err(e)))
            if found.server.url.is_some()
                && ["answered 401", "answered 403"]
                    .iter()
                    .any(|s| e.to_string().contains(s)) =>
        {
            ("signin", Vec::new(), None)
        }
        Some(Some(Err(e))) => ("error", Vec::new(), Some(e.to_string())),
    };
    let names = |map: &BTreeMap<String, String>| map.keys().cloned().collect::<Vec<_>>();
    CliServer {
        key,
        name: found.name,
        scope: found.scope,
        project: found.project,
        file: found.file.display().to_string(),
        command: found.server.command.clone(),
        args: found.server.args.clone(),
        url: found.server.url.clone(),
        env: if found.server.url.is_some() {
            names(&found.server.headers)
        } else {
            names(&found.server.env)
        },
        status,
        relayed,
        signed_in: found.signed_in,
        tools,
        error,
    }
}

/// A variable from Patchwork's environment or the login shell's, which is read once, since
/// the settings list the servers again while their tools are being read.
fn env_var(name: &str) -> Option<String> {
    static VARS: Mutex<BTreeMap<String, Option<String>>> = Mutex::new(BTreeMap::new());
    let mut vars = VARS.locked();
    vars.entry(name.into())
        .or_insert_with(|| {
            std::env::var(name)
                .ok()
                .or_else(|| crate::core::system::login_var(name))
        })
        .clone()
}

/// Claude Code's servers: its user servers, each project's local ones in `.claude.json`,
/// the project's shared `.mcp.json`, and the servers of the plugins the user turned on.
pub(super) fn claude_servers(file: &Path, projects: &[Project], check_sign_in: bool) -> Vec<Found> {
    type Check<'a> = &'a dyn Fn(&str) -> bool;
    let config: Value = std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let user_settings: Value = crate::core::provider::claude::home()
        .map(|home| home.join("settings.json"))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let credentials = std::cell::OnceCell::new();
    let signed_in = |name: &str, url: &str| {
        let credentials = credentials
            .get_or_init(|| crate::core::provider::claude::credentials().unwrap_or(Value::Null));
        crate::core::provider::claude::mcp_signed_in(credentials, name, url)
    };
    let mut out = Vec::new();
    let mut add = |map: &Value,
                   scope,
                   project: Option<&Project>,
                   file: &Path,
                   off: Check,
                   approved: Check| {
        for (name, server) in map.as_object().into_iter().flatten() {
            let value = if scope == "plugin" {
                server.clone()
            } else {
                super::plugins::expand_vars(server.clone(), &env_var)
            };
            let Ok(mut server) = serde_json::from_value::<McpServer>(value) else {
                continue;
            };
            server.disabled = off(name);
            out.push(Found {
                name: name.clone(),
                scope,
                project: project.map(|p| p.name.clone()),
                file: file.to_path_buf(),
                signed_in: check_sign_in
                    && server
                        .url
                        .as_deref()
                        .is_some_and(|url| signed_in(name, url)),
                server,
                approved: approved(name),
            });
        }
    };
    let all = |_: &str| true;
    add(&config["mcpServers"], "user", None, file, &|_| false, &all);
    if let Some(home) = crate::core::provider::claude::home() {
        for (plugin_file, servers) in
            super::plugins::claude_plugin_servers(&home, &user_settings, &env_var)
        {
            add(&servers, "plugin", None, &plugin_file, &|_| false, &all);
        }
    }
    for project in projects {
        let settings = &config["projects"][&project.path];
        let listed = |key: &str, name: &str| {
            settings[key]
                .as_array()
                .is_some_and(|names| names.iter().any(|n| n == name))
        };
        let off = |name: &str| {
            listed("disabledMcpServers", name) || listed("disabledMcpjsonServers", name)
        };
        add(
            &settings["mcpServers"],
            "local",
            Some(project),
            file,
            &off,
            &all,
        );
        let approved = |name: &str| {
            let names = |v: &Value| {
                v.as_array()
                    .is_some_and(|names| names.iter().any(|n| n == name))
            };
            settings["enableAllProjectMcpServers"] == true
                || names(&settings["enabledMcpjsonServers"])
                || user_settings["enableAllProjectMcpServers"] == true
                || names(&user_settings["enabledMcpjsonServers"])
        };
        let shared = Path::new(&project.path).join(".mcp.json");
        if let Some(json) = std::fs::read_to_string(&shared)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            add(
                &json["mcpServers"],
                "project",
                Some(project),
                &shared,
                &off,
                &approved,
            );
        }
    }
    out
}

/// Codex's servers: `[mcp_servers.*]` in its `config.toml`, and in each project's
/// `.codex/config.toml`, which Codex reads only in a project the user trusts.
pub(super) fn codex_servers(file: &Path, projects: &[Project], check_sign_in: bool) -> Vec<Found> {
    let user: Option<toml::Value> = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| toml::from_str(&t).ok());
    let trusted = |path: &str| {
        let level = user.as_ref().and_then(|u| {
            u.get("projects")?
                .get(path)?
                .get("trust_level")?
                .as_str()
                .map(String::from)
        });
        level.as_deref() == Some("trusted")
    };
    let mut out = toml_mcp_file(file, "user", None, true);
    for project in projects {
        let shared = Path::new(&project.path).join(".codex/config.toml");
        if shared == file {
            continue;
        }
        out.extend(toml_mcp_file(
            &shared,
            "project",
            Some(project),
            trusted(&project.path),
        ));
    }
    if check_sign_in && let Some(creds) = codex_credentials(file) {
        for found in &mut out {
            if let Some(url) = found.server.url.as_deref() {
                found.signed_in = has_codex_oauth_entry(&creds, &found.name, url);
            }
        }
    }
    out
}

fn codex_credentials(config_file: &Path) -> Option<Value> {
    let path = config_file.parent()?.join(".credentials.json");
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn has_codex_oauth_entry(creds: &Value, name: &str, url: &str) -> bool {
    let has_token = |entry: &Value| {
        entry["access_token"]
            .as_str()
            .or_else(|| entry["accessToken"].as_str())
            .or_else(|| entry["tokens"]["access_token"].as_str())
            .or_else(|| entry["tokens"]["accessToken"].as_str())
            .is_some_and(|t| !t.is_empty())
    };
    let matches_entry = |key: &str, entry: &Value| {
        if !has_token(entry) {
            return false;
        }
        let server_url = entry["server_url"]
            .as_str()
            .or_else(|| entry["serverUrl"].as_str())
            .or_else(|| entry["url"].as_str());
        let server_name = entry["server_name"]
            .as_str()
            .or_else(|| entry["serverName"].as_str());
        let url_ok =
            server_url.is_none_or(|u| u.trim_end_matches('/') == url.trim_end_matches('/'));
        url_ok
            && (key == name
                || key.starts_with(&format!("{name}|"))
                || server_name == Some(name)
                || server_url.is_some_and(|u| u.trim_end_matches('/') == url.trim_end_matches('/')))
    };
    for map in [
        creds.as_object(),
        creds.get("mcp_servers").and_then(Value::as_object),
        creds.get("mcpServers").and_then(Value::as_object),
    ]
    .into_iter()
    .flatten()
    {
        if map.iter().any(|(k, v)| matches_entry(k, v)) {
            return true;
        }
    }
    false
}

fn normalize_timeout(value: u64) -> Option<u64> {
    let secs = if value > 3600 {
        value.div_ceil(1000)
    } else {
        value
    };
    (1..=3600).contains(&secs).then_some(secs)
}

/// Grok Build's servers: `[mcp_servers.*]` in `$GROK_HOME/config.toml` and each project's
/// `.grok/config.toml`, approved when the project appears as trusted in
/// `$GROK_HOME/trusted_folders.toml`.
fn grok_servers(file: &Path, projects: &[Project]) -> Vec<Found> {
    let trusted_file = file.parent().map(|dir| dir.join("trusted_folders.toml"));
    let trust_doc: Option<toml::Value> = trusted_file
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| toml::from_str(&t).ok());
    let trusted = |path: &str| {
        trust_doc
            .as_ref()
            .and_then(|doc| doc.get("folders")?.get(path)?.get("trusted")?.as_bool())
            .unwrap_or(false)
    };
    let mut out = toml_mcp_file(file, "user", None, true);
    for project in projects {
        let shared = Path::new(&project.path).join(".grok/config.toml");
        if shared == file {
            continue;
        }
        out.extend(toml_mcp_file(
            &shared,
            "project",
            Some(project),
            trusted(&project.path),
        ));
    }
    out
}

/// Parses a `[mcp_servers.*]` TOML config file (shared by Codex and Grok Build).
fn toml_mcp_file(
    file: &Path,
    scope: &'static str,
    project: Option<&Project>,
    approved: bool,
) -> Vec<Found> {
    let Some(config) = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| toml::from_str::<toml::Value>(&t).ok())
    else {
        return Vec::new();
    };
    let strings = |v: Option<&toml::Value>| -> BTreeMap<String, String> {
        v.and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect()
    };
    let Some(servers) = config.get("mcp_servers").and_then(toml::Value::as_table) else {
        return Vec::new();
    };
    servers
        .iter()
        .filter_map(|(name, s)| {
            let text = |key: &str| s.get(key).and_then(toml::Value::as_str).map(String::from);
            let mut headers = strings(s.get("http_headers"));
            for (k, v) in strings(s.get("headers")) {
                headers.entry(k).or_insert(v);
            }
            for (header, var) in strings(s.get("env_http_headers")) {
                if let Some(val) = env_var(&var) {
                    headers.entry(header).or_insert(val);
                }
            }
            if let Some(var) = text("bearer_token_env_var")
                && let Some(token) = env_var(&var)
            {
                headers.insert("Authorization".into(), format!("Bearer {token}"));
            }
            let mut env = strings(s.get("env"));
            if let Some(vars) = s.get("env_vars").and_then(toml::Value::as_array) {
                for var in vars.iter().filter_map(toml::Value::as_str) {
                    if let Some(val) = env_var(var) {
                        env.entry(var.to_string()).or_insert(val);
                    }
                }
            }
            let timeout_secs = ["tool_timeout_sec", "timeout_secs", "timeout"]
                .into_iter()
                .find_map(|k| s.get(k).and_then(toml::Value::as_integer))
                .and_then(|v| u64::try_from(v).ok())
                .and_then(normalize_timeout);
            let command = text("command");
            let url = text("url");
            if command.is_none() && url.is_none() {
                return None;
            }
            let server = McpServer {
                command,
                args: s
                    .get("args")
                    .and_then(toml::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|a| a.as_str().map(String::from))
                    .collect(),
                env,
                cwd: text("cwd"),
                url,
                headers,
                timeout_secs,
                disabled: s.get("enabled").and_then(toml::Value::as_bool) == Some(false)
                    || s.get("disabled").and_then(toml::Value::as_bool) == Some(true),
                ..Default::default()
            };
            Some(Found {
                name: name.clone(),
                scope,
                project: project.map(|p| p.name.clone()),
                file: file.to_path_buf(),
                server,
                approved,
                signed_in: false,
            })
        })
        .collect()
}

/// Antigravity's servers: `~/.gemini/config/mcp_config.json` (`mcpServers` map).
fn antigravity_servers(file: &Path) -> Vec<Found> {
    json_mcp_servers_file(file, "user", None, true)
}

/// OpenCode's servers: `~/.config/opencode/opencode.jsonc|json` and project `opencode.jsonc|json`.
fn opencode_servers(file: &Path, projects: &[Project], check_sign_in: bool) -> Vec<Found> {
    let mut out = opencode_file(file, "user", None, true);
    for project in projects {
        for shared in opencode_project_config_files(Path::new(&project.path)) {
            if shared == file {
                continue;
            }
            // Project OpenCode configs have no separate user-owned trust ledger; display them as
            // unapproved instead of executing repo-defined commands automatically.
            out.extend(opencode_file(&shared, "project", Some(project), false));
        }
    }
    if check_sign_in && let Some(auth) = opencode_mcp_auth() {
        for found in &mut out {
            if let Some(url) = found.server.url.as_deref()
                && let Some(entry) = auth.get(&found.name)
            {
                let has_token = entry["tokens"]["accessToken"]
                    .as_str()
                    .or_else(|| entry["tokens"]["access_token"].as_str())
                    .or_else(|| entry["accessToken"].as_str())
                    .or_else(|| entry["access_token"].as_str())
                    .is_some_and(|t| !t.is_empty());
                let url_ok = entry["serverUrl"]
                    .as_str()
                    .is_none_or(|u| u.trim_end_matches('/') == url.trim_end_matches('/'));
                found.signed_in = has_token && url_ok;
            }
        }
    }
    out
}

fn opencode_mcp_auth() -> Option<Value> {
    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            crate::platform::files::paths::home_dir().map(|h| h.join(".local").join("share"))
        })?;
    let text = std::fs::read_to_string(data_dir.join("opencode").join("mcp-auth.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn opencode_file(
    file: &Path,
    scope: &'static str,
    project: Option<&Project>,
    approved: bool,
) -> Vec<Found> {
    let Some(raw) = std::fs::read_to_string(file).ok() else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&strip_jsonc(&raw)) else {
        return Vec::new();
    };
    let Some(mcp_root) = doc.get("mcp").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mcp_map = mcp_root
        .get("servers")
        .and_then(Value::as_object)
        .filter(|s| !s.contains_key("command") && !s.contains_key("url"))
        .unwrap_or(mcp_root);
    let string_map = |v: Option<&Value>| -> BTreeMap<String, String> {
        v.and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect()
    };
    mcp_map
        .iter()
        .filter_map(|(name, entry)| {
            let obj = entry.as_object()?;
            let kind = obj.get("type").and_then(Value::as_str);
            let disabled = obj.get("enabled").and_then(Value::as_bool) == Some(false)
                || obj.get("disabled").and_then(Value::as_bool) == Some(true);
            let timeout_secs = ["timeout", "timeoutSecs", "timeout_secs"]
                .into_iter()
                .find_map(|k| obj.get(k).and_then(Value::as_u64))
                .and_then(normalize_timeout);
            let server = match kind {
                Some("local") | None if obj.get("command").is_some() => {
                    let (command, args) = match obj.get("command") {
                        Some(Value::Array(items)) => {
                            let mut words =
                                items.iter().filter_map(Value::as_str).map(String::from);
                            (Some(words.next()?), words.collect())
                        }
                        Some(Value::String(cmd)) => (
                            Some(cmd.clone()),
                            obj.get("args")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str)
                                .map(String::from)
                                .collect(),
                        ),
                        _ => return None,
                    };
                    let mut env = string_map(obj.get("environment"));
                    for (k, v) in string_map(obj.get("env")) {
                        env.entry(k).or_insert(v);
                    }
                    McpServer {
                        command,
                        args,
                        env,
                        cwd: obj.get("cwd").and_then(Value::as_str).map(String::from),
                        timeout_secs,
                        disabled,
                        ..Default::default()
                    }
                }
                Some("remote") | None if obj.get("url").is_some() => McpServer {
                    url: obj.get("url").and_then(Value::as_str).map(String::from),
                    headers: string_map(obj.get("headers")),
                    timeout_secs,
                    disabled,
                    ..Default::default()
                },
                _ => return None,
            };
            Some(Found {
                name: name.clone(),
                scope,
                project: project.map(|p| p.name.clone()),
                file: file.to_path_buf(),
                server,
                approved,
                signed_in: false,
            })
        })
        .collect()
}

/// Qwen Code's servers: `~/.qwen/settings.json` and project `.qwen/settings.json`.
fn qwen_servers(file: &Path, projects: &[Project]) -> Vec<Found> {
    let mut out = json_mcp_servers_file(file, "user", None, true);
    for project in projects {
        let shared = Path::new(&project.path).join(".qwen/settings.json");
        if shared == file {
            continue;
        }
        out.extend(json_mcp_servers_file(
            &shared,
            "project",
            Some(project),
            false,
        ));
    }
    out
}

/// Kimi Code's servers: `~/.kimi-code/mcp.json` (or `~/.kimi/mcp.json`) and project
/// `.kimi-code/mcp.json` or `.kimi/mcp.json`.
fn kimi_servers(file: &Path, projects: &[Project]) -> Vec<Found> {
    let mut out = json_mcp_servers_file(file, "user", None, true);
    for project in projects {
        for rel in [".kimi-code/mcp.json", ".kimi/mcp.json"] {
            let shared = Path::new(&project.path).join(rel);
            if shared == file {
                continue;
            }
            out.extend(json_mcp_servers_file(
                &shared,
                "project",
                Some(project),
                false,
            ));
        }
    }
    out
}

/// Auggie's servers: `~/.augment/settings.json` and project `.augment/settings.json`.
fn auggie_servers(file: &Path, projects: &[Project]) -> Vec<Found> {
    let mut out = json_mcp_servers_file(file, "user", None, true);
    for project in projects {
        let shared = Path::new(&project.path).join(".augment/settings.json");
        if shared == file {
            continue;
        }
        out.extend(json_mcp_servers_file(
            &shared,
            "project",
            Some(project),
            false,
        ));
    }
    out
}

/// Reads a standard `{"mcpServers": {...}}` JSON/JSONC file (Antigravity, Qwen, Kimi, Auggie).
fn json_mcp_servers_file(
    file: &Path,
    scope: &'static str,
    project: Option<&Project>,
    approved: bool,
) -> Vec<Found> {
    let Some(raw) = std::fs::read_to_string(file).ok() else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&strip_jsonc(&raw)) else {
        return Vec::new();
    };
    let Some(servers) = doc.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    let string_map = |v: Option<&Value>| -> BTreeMap<String, String> {
        v.and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect()
    };
    servers
        .iter()
        .filter_map(|(name, entry)| {
            let obj = entry.as_object()?;
            let command = obj.get("command").and_then(Value::as_str).map(String::from);
            // Qwen prefers `httpUrl` for Streamable HTTP, Antigravity also accepts `serverUrl`.
            let url = obj
                .get("httpUrl")
                .or_else(|| obj.get("url"))
                .or_else(|| obj.get("serverUrl"))
                .and_then(Value::as_str)
                .map(String::from);
            if command.is_none() && url.is_none() {
                return None;
            }
            let disabled = obj.get("disabled").and_then(Value::as_bool) == Some(true)
                || obj.get("enabled").and_then(Value::as_bool) == Some(false);
            let timeout_secs = ["timeout", "timeoutSecs", "timeout_secs"]
                .into_iter()
                .find_map(|k| obj.get(k).and_then(Value::as_u64))
                .and_then(normalize_timeout);
            let server = McpServer {
                command,
                args: obj
                    .get("args")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect(),
                env: string_map(obj.get("env")),
                cwd: obj.get("cwd").and_then(Value::as_str).map(String::from),
                url,
                headers: string_map(obj.get("headers")),
                timeout_secs,
                disabled,
                ..Default::default()
            };
            Some(Found {
                name: name.clone(),
                scope,
                project: project.map(|p| p.name.clone()),
                file: file.to_path_buf(),
                server,
                approved,
                signed_in: false,
            })
        })
        .collect()
}
