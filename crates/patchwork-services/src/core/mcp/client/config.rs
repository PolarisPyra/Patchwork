//! The servers in `mcp/`: reading and saving them, their stored secrets, and matching a CLI's servers against them.

use crate::core::Error;
use crate::core::system::Locked;
use std::collections::BTreeMap;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{live_servers, pool};
use crate::core::provider::AgentKind;

// The limits MCP servers run within, the config folder, and the lock on the config files.
// the running servers, and the lock on the config files.
const CONFIG_DIR: &str = "mcp";
pub(crate) const PROTOCOL: &str = "2025-11-25";
/// Starting a server and listing its tools; `npx` may download the server first.
pub(super) const START_TIMEOUT: Duration = Duration::from_secs(90);
/// A tool call, which may run a long job.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(600);
/// Any other request a CLI sends through the relay, such as listing tools or resources.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a server that failed to start is left before the next start is tried.
pub(super) const RETRY_AFTER: Duration = Duration::from_secs(30);
/// The longest tool name endpoints accept.
pub(super) const MAX_NAME: usize = 64;
/// The most tools a request may offer: OpenAI's limit, which other endpoints share.
pub(super) const MAX_TOOLS: usize = 128;
/// How often a call checks whether its turn was stopped.
pub(super) const POLL: Duration = Duration::from_millis(200);

static DIR: OnceLock<PathBuf> = OnceLock::new();
/// Serializes changes to the config files.
static WRITE: Mutex<()> = Mutex::new(());
static CONFIG_CACHE: OnceLock<Mutex<ConfigCache>> = OnceLock::new();

#[derive(Clone, PartialEq, Eq)]
struct FileStamp {
    modified: Option<SystemTime>,
    len: u64,
    #[cfg(unix)]
    ino: u64,
}

#[derive(Default)]
struct ConfigCache {
    version: u64,
    folder: PathBuf,
    stamps: BTreeMap<String, FileStamp>,
    servers: Arc<BTreeMap<String, McpServer>>,
}

fn config_cache() -> std::sync::MutexGuard<'static, ConfigCache> {
    CONFIG_CACHE.get_or_init(Default::default).locked()
}

fn invalidate_config_cache() {
    let mut cache = config_cache();
    cache.version = cache.version.wrapping_add(1);
    cache.folder.clear();
    cache.stamps.clear();
    cache.servers = Arc::default();
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub args: Vec<String>,
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth_client_secret: Option<String>,
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub disabled: bool,
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub disabled_tools: Vec<String>,
    #[serde(
        default,
        deserialize_with = "null_as_default",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub share: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_providers: Option<Vec<AgentKind>>,
}

/// Local session adapters. Older configurations supplied servers to ACP only.
pub const SESSION_PROVIDERS: [AgentKind; 6] = [
    AgentKind::Antigravity,
    AgentKind::Grok,
    AgentKind::Qwen,
    AgentKind::Kimi,
    AgentKind::Auggie,
    AgentKind::OpenCode,
];

impl McpServer {
    #[must_use]
    pub fn call_timeout(&self) -> Duration {
        self.timeout_secs
            .filter(|s| (1..=3600).contains(s))
            .map_or(CALL_TIMEOUT, Duration::from_secs)
    }

    #[must_use]
    pub fn session_enabled(&self, agent: AgentKind) -> bool {
        SESSION_PROVIDERS.contains(&agent)
            && self
                .session_providers
                .as_ref()
                .map_or(agent != AgentKind::OpenCode, |agents| {
                    agents.contains(&agent)
                })
    }
    pub fn set_session_enabled(&mut self, agent: AgentKind, on: bool) {
        self.session_providers = Some(
            SESSION_PROVIDERS
                .into_iter()
                .filter(|a| {
                    if *a == agent {
                        on
                    } else {
                        self.session_enabled(*a)
                    }
                })
                .collect(),
        );
    }
}

/// A server's environment, header, and OAuth client secret values, kept in the credential store.
#[derive(Default, Serialize, Deserialize)]
struct Secrets {
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    oauth_client_secret: Option<String>,
}

#[derive(Default)]
pub(crate) struct Config {
    pub(crate) mcp_servers: BTreeMap<String, McpServer>,
}

/// A server as the settings show it, without its environment and header values.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerView {
    pub name: String,
    #[serde(flatten)]
    pub server: McpServer,
    /// `off`, `starting`, `ready`, `signin` for a server at a URL that wants a sign-in, `cli`
    /// for one that lets only other apps sign in and is left to Claude Code and Codex, or
    /// `error`.
    pub status: &'static str,
    pub tools: Vec<ToolInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resources: Vec<ResourceInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resource_templates: Vec<ResourceTemplateInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompts: Vec<PromptInfo>,
    pub protocol_summary: Option<String>,
    pub error: Option<String>,
    /// Whether Patchwork holds a sign-in to the server, for one at a URL.
    pub signed_in: bool,
    /// See `identity`.
    pub identity: String,
    /// The file it is configured in.
    pub file: String,
}

/// A server's tool, as the settings list it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

/// A server's resource, as discovered via `resources/list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceInfo {
    pub uri: String,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

/// A server's resource template, as discovered via `resources/templates/list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceTemplateInfo {
    pub uri_template: String,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

/// A server's prompt, as discovered via `prompts/list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptInfo {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arguments: Vec<String>,
}

/// A tool as an API turn offers it to the model.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnTool {
    /// `mcp__server__tool`, cut to what endpoints accept.
    pub name: String,
    pub server: String,
    pub tool: String,
    pub description: String,
    pub parameters: Value,
    pub read_only: bool,
}

/// Sets the config folder and starts the enabled servers; called once when the server opens.
pub fn init(config_dir: &Path) {
    let _ = DIR.set(config_dir.to_path_buf());
    invalidate_config_cache();
    std::thread::spawn(|| {
        let _ = live_servers();
    });
}

/// Sets the config folder alone, for a process that reads a server and starts none: the
/// launcher a CLI outside Patchwork starts a server through.
pub(crate) fn set_dir(config_dir: &Path) {
    let _ = DIR.set(config_dir.to_path_buf());
    invalidate_config_cache();
}

/// The folder Patchwork's own servers are configured in, a file each.
pub fn dir() -> PathBuf {
    DIR.get().cloned().unwrap_or_default().join(CONFIG_DIR)
}

fn file(name: &str) -> PathBuf {
    dir().join(format!("{name}.json"))
}

/// Each `.json` file in `mcp/`, by its name without `.json`; a file that is not valid JSON is
/// left out.
pub(crate) fn read_config() -> Config {
    Config {
        mcp_servers: (*read_config_arc()).clone(),
    }
}

fn read_config_arc() -> Arc<BTreeMap<String, McpServer>> {
    let folder = dir();
    let start_version = config_cache().version;
    let mut stamps = BTreeMap::new();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
            .filter(|n| {
                *n != crate::core::mcp::OWN_SERVER
                    && crate::core::system::files::paths::is_plain_file_name(n)
            })
        else {
            continue;
        };
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let stamp = FileStamp {
            modified: meta.modified().ok(),
            len: meta.len(),
            #[cfg(unix)]
            ino: meta.ino(),
        };
        let name = name.to_string();
        stamps.insert(name.clone(), stamp);
        files.push((name, path));
    }
    {
        let cache = config_cache();
        if cache.version == start_version && cache.folder == folder && cache.stamps == stamps {
            return Arc::clone(&cache.servers);
        }
    }
    let mut mcp_servers = BTreeMap::new();
    for (name, path) in files {
        if let Some(server) =
            crate::core::system::files::paths::read_json_or_default::<Option<McpServer>>(&path)
        {
            mcp_servers.insert(name, server);
        }
    }
    let servers = Arc::new(mcp_servers);
    let mut cache = config_cache();
    if cache.version == start_version {
        cache.folder = folder;
        cache.stamps = stamps;
        cache.servers = Arc::clone(&servers);
    }
    servers
}

/// How many servers `config_dir` configures, how many of them are on, and how many of those are
/// shared, for the launch's system report; it reads before [`init`] sets the folder.
#[must_use]
pub fn counts(config_dir: &Path) -> (usize, usize, usize) {
    let servers = read_config_in(&config_dir.join(CONFIG_DIR)).mcp_servers;
    let on: Vec<_> = servers.values().filter(|s| !s.disabled).collect();
    let shared = on.iter().filter(|s| s.share).count();
    (servers.len(), on.len(), shared)
}

fn read_config_in(folder: &Path) -> Config {
    let mut mcp_servers = BTreeMap::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
            .filter(|n| {
                *n != crate::core::mcp::OWN_SERVER
                    && crate::core::system::files::paths::is_plain_file_name(n)
            })
        else {
            continue;
        };
        if let Some(server) =
            crate::core::system::files::paths::read_json_or_default::<Option<McpServer>>(&path)
        {
            mcp_servers.insert(name.to_string(), server);
        }
    }
    Config { mcp_servers }
}

#[must_use]
pub fn list() -> Vec<ServerView> {
    let servers = read_config_arc();
    let prepared: Vec<_> = servers
        .iter()
        .map(|(name, server)| {
            let runs_here = super::oauth::runs_here(name, server);
            let config = resolved(name, server);
            let signed_in = server
                .url
                .as_deref()
                .is_some_and(|url| super::oauth::signed_in(name, url));
            (name.clone(), server.clone(), runs_here, config, signed_in)
        })
        .collect();
    let (needs_sync, states): (bool, Vec<_>) = {
        let pool = pool();
        let needs_sync = prepared.iter().any(|(name, _, runs_here, config, _)| {
            *runs_here && !pool.get(name).is_some_and(|e| e.config == *config)
        }) || pool.keys().any(|name| {
            prepared
                .binary_search_by(|(n, ..)| n.as_str().cmp(name.as_str()))
                .ok()
                .is_none_or(|i| !prepared[i].2)
        });
        let states = prepared
            .iter()
            .map(|(name, server, runs_here, config, _)| {
                let running = pool.get(name).filter(|e| e.config == *config);
                let mut protocol_summary = None;
                let mut resources = Vec::new();
                let mut resource_templates = Vec::new();
                let mut prompts = Vec::new();
                let state = match running {
                    _ if server.disabled => ("off", Vec::new(), None),
                    _ if !*runs_here => ("cli", Vec::new(), None),
                    None => ("starting", Vec::new(), None),
                    Some(entry) => match &*entry.state.locked() {
                        super::ConnState::Idle | super::ConnState::Starting => {
                            ("starting", Vec::new(), None)
                        }
                        super::ConnState::Ready(conn) if !conn.alive() => {
                            ("error", Vec::new(), Some(conn.exit_reason()))
                        }
                        super::ConnState::Ready(conn) => {
                            let caps = &conn.info["capabilities"];
                            let mut labels = vec![format!(
                                "MCP {}",
                                conn.info["protocolVersion"].as_str().unwrap_or_default()
                            )];
                            for (key, label) in [
                                ("tools", "Tools"),
                                ("resources", "Resources"),
                                ("prompts", "Prompts"),
                                ("logging", "Logging"),
                                ("completions", "Completions"),
                            ] {
                                if caps[key].is_object() {
                                    labels.push(label.to_string());
                                }
                            }
                            if caps["resources"]["subscribe"] == true {
                                labels.push("Subscriptions".into());
                            }
                            protocol_summary = Some(labels.join(" · "));
                            resources = conn.resource_infos();
                            resource_templates = conn.resource_template_infos();
                            prompts = conn.prompt_infos();
                            ("ready", conn.tool_infos(), None)
                        }
                        super::ConnState::Failed(e, _)
                            if server.url.is_some()
                                && super::http::needs_sign_in(&e.to_string()) =>
                        {
                            ("signin", Vec::new(), Some(e.to_string()))
                        }
                        super::ConnState::Failed(e, _) => {
                            ("error", Vec::new(), Some(e.to_string()))
                        }
                    },
                };
                (
                    state,
                    resources,
                    resource_templates,
                    prompts,
                    protocol_summary,
                )
            })
            .collect();
        (needs_sync, states)
    };
    if needs_sync {
        restart_changed();
    }
    prepared
        .into_iter()
        .zip(states)
        .map(
            |(
                (name, mut server, _, config, signed_in),
                ((status, tools, error), resources, resource_templates, prompts, protocol_summary),
            )| {
                let identity = identity(&config);
                let file = file(&name).display().to_string();
                for value in server.env.values_mut().chain(server.headers.values_mut()) {
                    value.clear();
                }
                if server.oauth_client_secret.is_some() {
                    server.oauth_client_secret = Some(String::new());
                }
                ServerView {
                    name,
                    server,
                    status,
                    tools,
                    resources,
                    resource_templates,
                    prompts,
                    protocol_summary,
                    error,
                    signed_in,
                    identity,
                    file,
                }
            },
        )
        .collect()
}

/// Adds or changes a server; `previous` is its old name when renamed.
///
/// # Errors
///
/// Returns an error when the name is empty or not a plain file name, the server has neither a
/// command nor an `http(s)` URL, or storing its secrets or writing or removing its config file
/// fails.
pub fn save(name: &str, previous: Option<String>, server: McpServer) -> Result<(), Error> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Give the server a name".into());
    }
    if !crate::core::system::files::paths::is_plain_file_name(&name) {
        return Err("The name cannot start with a dot or have any of / \\ : * ? \" < > |".into());
    }
    if name == crate::core::mcp::OWN_SERVER {
        return Err(format!(
            "The name {} is reserved for Patchwork",
            crate::core::mcp::OWN_SERVER
        )
        .into());
    }
    validate(&server)?;
    if previous
        .as_deref()
        .is_some_and(|old| !crate::core::system::files::paths::is_plain_file_name(old))
    {
        return Err("Invalid previous MCP server name".into());
    }
    let guard = WRITE.locked();
    let old = previous.clone().unwrap_or_else(|| name.clone());
    if previous.as_deref() != Some(&name) && file(&name).try_exists().map_err(|e| e.to_string())? {
        return Err("An MCP server already uses this name".into());
    }
    // An empty value keeps the one the server has now, from the store or the file.
    let kept = read_config_arc()
        .get(&old)
        .map(|s| resolved(&old, s))
        .unwrap_or_default();
    if (kept.url != server.url
        && (server.headers.values().any(String::is_empty)
            || server.oauth_client_secret.as_deref() == Some("")))
        || (kept.command != server.command && server.env.values().any(String::is_empty))
    {
        return Err("Reenter stored values when changing the MCP server destination".into());
    }
    let mut server = server;
    let oauth_client_secret = match server.oauth_client_secret.take() {
        Some(secret) if secret.is_empty() => kept.oauth_client_secret.filter(|s| !s.is_empty()),
        Some(secret) => Some(secret),
        None => None,
    };
    if oauth_client_secret.is_some() {
        server.oauth_client_secret = Some(String::new());
    }
    let secrets = Secrets {
        env: take_values(&mut server.env, &kept.env),
        headers: take_values(&mut server.headers, &kept.headers),
        oauth_client_secret,
    };
    if secrets.env.is_empty() && secrets.headers.is_empty() && secrets.oauth_client_secret.is_none()
    {
        crate::core::provider::api::delete_secret(&secret_name(&name));
    } else {
        let text = serde_json::to_string(&secrets).map_err(|e| e.to_string())?;
        crate::core::provider::api::store_secret(&secret_name(&name), &text)?;
    }
    write_server(&name, &server)?;
    if let Some(previous) = previous.filter(|p| *p != name) {
        remove_file(&previous)?;
        evict_from_pool(&previous);
        crate::core::provider::api::delete_secret(&secret_name(&previous));
        super::oauth::forget(&previous);
    }
    invalidate_config_cache();
    drop(guard);
    restart_changed();
    crate::core::mcp::bridge::export::resync();
    Ok(())
}

/// Empties each value, returning the values to store: the one given, or else the kept one.
fn take_values(
    values: &mut BTreeMap<String, String>,
    kept: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (key, value) in values.iter_mut() {
        let value = match std::mem::take(value) {
            v if v.is_empty() => kept.get(key).cloned().unwrap_or_default(),
            v => v,
        };
        if !value.is_empty() {
            out.insert(key.clone(), value);
        }
    }
    out
}

fn secret_name(name: &str) -> String {
    format!("mcp/{name}")
}

/// The server as it runs: its stored values filled in, and without the tools turned off or
/// the sharing, which change only who uses it, so changing them restarts nothing.
pub(crate) fn resolved(name: &str, server: &McpServer) -> McpServer {
    let mut server = McpServer {
        disabled_tools: Vec::new(),
        share: false,
        session_providers: None,
        ..server.clone()
    };
    if server
        .env
        .values()
        .chain(server.headers.values())
        .any(String::is_empty)
        || server.oauth_client_secret.as_deref() == Some("")
    {
        let stored: Secrets = crate::core::provider::api::read_secret(&secret_name(name))
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        for (values, stored) in [
            (&mut server.env, stored.env),
            (&mut server.headers, stored.headers),
        ] {
            for (key, value) in values.iter_mut() {
                if value.is_empty()
                    && let Some(v) = stored.get(key)
                {
                    value.clone_from(v);
                }
            }
        }
        if server.oauth_client_secret.as_deref() == Some("") {
            server.oauth_client_secret = stored.oauth_client_secret;
        }
    }
    server
}

/// Removes `name` from the connection pool and stops it outside the global pool lock so slow
/// stdio shutdowns never block unrelated MCP operations.
fn evict_from_pool(name: &str) {
    let evicted = pool().remove(name);
    if let Some(entry) = evicted {
        entry.stop();
    }
}

/// Removes the MCP server `name` and stops it.
///
/// # Errors
///
/// Returns an error when the server's config file cannot be deleted.
pub fn remove(name: &str) -> Result<(), Error> {
    let _guard = WRITE.locked();
    remove_file(name)?;
    invalidate_config_cache();
    evict_from_pool(name);
    crate::core::provider::api::delete_secret(&secret_name(name));
    super::oauth::forget(name);
    crate::core::mcp::bridge::export::resync();
    Ok(())
}

/// Stops a server and starts it again, e.g. after it failed.
pub fn restart(name: &str) {
    invalidate_config_cache();
    evict_from_pool(name);
    restart_changed();
}

fn write_server(name: &str, server: &McpServer) -> Result<(), Error> {
    let text = serde_json::to_string_pretty(server).map_err(|e| e.to_string())?;
    crate::core::system::files::paths::write_private(&file(name), &text)
}

fn remove_file(name: &str) -> Result<(), Error> {
    if !crate::core::system::files::paths::is_plain_file_name(name) {
        return Err("Invalid MCP server name".into());
    }
    match std::fs::remove_file(file(name)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string().into()),
        _ => Ok(()),
    }
}

/// Starts, in the background, each enabled server that is not running as configured.
pub(crate) fn restart_changed() {
    std::thread::spawn(|| {
        let _ = live_servers();
    });
}

#[must_use]
pub(crate) fn server_names() -> Vec<String> {
    read_config_arc().keys().cloned().collect()
}

/// Patchwork's enabled servers set to be shared that run as a command, as they run, for a
/// CLI's servers to be matched against.
#[must_use]
pub fn shared_servers() -> Vec<(String, McpServer)> {
    read_config_arc()
        .iter()
        .filter(|(_, s)| s.share && !s.disabled && s.command.is_some())
        .map(|(name, s)| {
            let server = resolved(name, s);
            (name.clone(), server)
        })
        .collect()
}

/// Names of enabled Patchwork MCP servers that run in Patchwork and can be relayed to ACP agents.
#[must_use]
pub(crate) fn relay_server_names(agent: AgentKind) -> Vec<String> {
    read_config_arc()
        .iter()
        .filter(|(name, s)| {
            s.session_enabled(agent)
                && name.as_str() != crate::core::mcp::OWN_SERVER
                && super::oauth::runs_here(name, s)
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// What makes a server the same server wherever it is configured: how it starts, or where
/// it is, and what it is given, as a short hash that stays the same across builds.
pub fn identity(server: &McpServer) -> String {
    let mut map = serde_json::Map::new();
    map.insert(
        "command".into(),
        json!(server.command.as_deref().map(str::trim)),
    );
    map.insert("args".into(), json!(server.args));
    map.insert("env".into(), json!(server.env));
    map.insert("url".into(), json!(server.url));
    map.insert("headers".into(), json!(server.headers));
    if let Some(cwd) = server
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        map.insert("cwd".into(), json!(cwd));
    }
    let text = Value::Object(map).to_string();
    // FNV-1a, 64-bit.
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// Whether a CLI's server is the same as one of Patchwork's: the same command, arguments,
/// working directory, and environment, so it would be a second copy of it.
#[must_use]
pub fn same_server(cli: &McpServer, ours: &McpServer) -> bool {
    let command = |s: &McpServer| s.command.as_deref().map(str::trim).map(String::from);
    let cwd = |s: &McpServer| {
        s.cwd
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .map(String::from)
    };
    command(cli).is_some()
        && command(cli) == command(ours)
        && cli.args == ours.args
        && cli.env == ours.env
        && cwd(cli) == cwd(ours)
}

pub(super) fn validate(server: &McpServer) -> Result<(), Error> {
    if let Some(secs) = server.timeout_secs
        && !(1..=3600).contains(&secs)
    {
        return Err("MCP timeout must be between 1 and 3600 seconds".into());
    }
    match (&server.command, &server.url) {
        (Some(cmd), None) if !cmd.trim().is_empty() && server.headers.is_empty() => {
            if cmd.contains('\0')
                || server.args.iter().any(|arg| arg.contains('\0'))
                || server
                    .cwd
                    .as_deref()
                    .is_some_and(|cwd| cwd.trim().is_empty() || cwd.contains('\0'))
                || server
                    .env
                    .iter()
                    .any(|(k, v)| k.is_empty() || k.contains(['=', '\0']) || v.contains('\0'))
            {
                return Err(
                    "Invalid MCP command, working directory, or environment variable".into(),
                );
            }
        }
        (None, Some(raw))
            if server.env.is_empty() && server.args.is_empty() && server.cwd.is_none() =>
        {
            let url = url::Url::parse(raw).map_err(|_invalid| "Invalid MCP URL")?;
            if !url.username().is_empty()
                || url.password().is_some()
                || url.fragment().is_some()
                || !(url.scheme() == "https"
                    || url.scheme() == "http" && super::oauth::is_loopback_host(&url))
            {
                return Err(
                    "Use HTTPS or loopback HTTP without URL credentials or fragments".into(),
                );
            }
            let mut names = std::collections::HashSet::new();
            for (key, value) in &server.headers {
                let name = ureq::http::HeaderName::from_bytes(key.as_bytes())
                    .map_err(|_invalid| "Invalid MCP header name")?;
                ureq::http::HeaderValue::from_str(value)
                    .map_err(|_invalid| "Invalid MCP header value")?;
                if matches!(
                    name.as_str(),
                    "host"
                        | "connection"
                        | "transfer-encoding"
                        | "content-length"
                        | "content-type"
                        | "accept"
                        | "mcp-session-id"
                        | "mcp-protocol-version"
                        | "proxy-authorization"
                ) || !names.insert(name)
                {
                    return Err("Duplicate or reserved MCP header".into());
                }
            }
        }
        _ => {
            return Err(
                "Use a command with arguments and environment variables or a URL with headers"
                    .into(),
            );
        }
    }
    Ok(())
}
