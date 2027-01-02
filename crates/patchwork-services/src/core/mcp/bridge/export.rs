//! Exporting Patchwork's MCP servers into installed CLIs' user configs when sharing is enabled,
//! so a CLI started outside Patchwork gets them under their own names.
//!
//! Supported CLIs (declared via `providers::capabilities(agent).cli_export`): Claude Code,
//! Codex, Antigravity (`agy`), and Grok Build (`grok`). OpenCode has no `mcp remove` subcommand
//! and keeps user comments in `opencode.jsonc`, so Patchwork leaves its user file untouched and
//! shares servers per session instead.
//!
//! A stdio server is written as Patchwork's binary with `--mcp-launch <name>`, so secrets stay
//! in Patchwork's vault and never enter CLI arguments or external config files. A URL server is
//! written as its URL; only CLIs with an external header helper (`headersHelper` on Claude Code)
//! receive URL servers that have custom headers. User-owned entries are preserved via the ledger.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde_json::json;

use super::clis::servers_for;
use super::launch::{HEADERS_ARG, LAUNCH_ARG, launched};
use super::providers::{CLI_PROVIDERS, capabilities, cli_key};
use crate::core::mcp::client::{McpServer, read_config};
use crate::core::mcp::naming::OWN_SERVER;
use crate::core::provider::AgentKind;
use crate::core::system::Locked;

/// The file in the state folder that records the entries Patchwork wrote, by CLI and name.
const LEDGER: &str = "cli-mcp.json";

/// Keeps two syncs from running at once, which would each add the same entries.
static REGISTERING: Mutex<()> = Mutex::new(());

/// Whether the servers are shared, so a change to one is passed on to the CLIs.
static SHARING: AtomicBool = AtomicBool::new(false);

/// An entry Patchwork writes for one of its servers: a command, or a URL.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    /// The command Claude Code runs for the server's headers.
    #[serde(skip_serializing_if = "Option::is_none")]
    headers_helper: Option<String>,
}

impl Entry {
    /// What the ledger keeps to tell whether the entry in the CLI's config is still this one.
    fn fingerprint(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Whether the CLI's `current` entry starts or reaches what this one does.
    fn matches(&self, current: &McpServer) -> bool {
        current.command == self.command && current.args == self.args && current.url == self.url
    }
}

/// A change to one CLI's config.
#[derive(Debug, PartialEq)]
enum Step {
    Add(String, Entry),
    Remove(String),
}

/// The entries Patchwork wrote, by CLI and then by name, with each one's fingerprint.
type Ledger = BTreeMap<String, BTreeMap<String, String>>;

/// Writes Patchwork's enabled servers into every export-capable installed CLI's user config when
/// `share` is set, and removes Patchwork-owned entries when not.
///
/// Runs the CLIs' own commands, so call it off the main thread. A debug build changes nothing
/// unless `PATCHWORK_SHARE_MCP` is set, so it leaves entries written by the released app intact.
pub fn register(share: bool) {
    if cfg!(debug_assertions) && std::env::var_os("PATCHWORK_SHARE_MCP").is_none() {
        return;
    }
    SHARING.store(share, Ordering::SeqCst);
    let _guard = REGISTERING.locked();
    sync_locked(SHARING.load(Ordering::SeqCst));
}

fn sync_locked(share: bool) {
    let Some(program) = launcher_program() else {
        return;
    };
    let file = crate::core::system::dirs().state.join(LEDGER);
    let mut ledger: Ledger = crate::core::system::files::paths::read_json_or_default(&file);
    let servers = if share {
        read_config().mcp_servers
    } else {
        BTreeMap::new()
    };
    for agent in CLI_PROVIDERS
        .into_iter()
        .filter(|a| capabilities(*a).cli_export)
    {
        let Ok(cli) = crate::core::provider::agent_binary(agent) else {
            continue;
        };
        let found = servers_for(agent, &[], false);
        let current: BTreeMap<String, McpServer> = found
            .into_iter()
            .filter(|f| f.scope == "user")
            .map(|f| (f.name, f.server))
            .collect();
        let wanted = wanted(&servers, &program, agent);
        let owned = ledger.entry(cli_key(agent).to_string()).or_default();
        owned.retain(|name, _| current.contains_key(name));
        for step in plan(&current, &wanted, owned) {
            if apply(agent, &cli, &step) {
                match step {
                    Step::Add(name, entry) => owned.insert(name, entry.fingerprint()),
                    Step::Remove(name) => owned.remove(&name),
                };
            }
        }
    }
    ledger.retain(|_, owned| !owned.is_empty());
    let text = serde_json::to_string_pretty(&ledger).unwrap_or_default();
    if let Err(e) = crate::core::system::files::paths::write_private(&file, &text) {
        log::warn!(error:% = e; "could not record the MCP entries Patchwork wrote: {{error}}");
    }
}

pub(crate) fn resync() {
    if SHARING.load(Ordering::SeqCst) {
        std::thread::spawn(|| {
            if cfg!(debug_assertions) && std::env::var_os("PATCHWORK_SHARE_MCP").is_none() {
                return;
            }
            let _guard = REGISTERING.locked();
            if SHARING.load(Ordering::SeqCst) {
                sync_locked(true);
            }
        });
    }
}

/// The program a CLI's config should start: the AppImage file rather than the binary inside its
/// mount, which goes away when Patchwork quits.
fn launcher_program() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .or_else(crate::core::provider::hooks::own_program)
}

/// The entry for each of `servers` that `agent` can take, by name.
fn wanted(
    servers: &BTreeMap<String, McpServer>,
    program: &Path,
    agent: AgentKind,
) -> BTreeMap<String, Entry> {
    servers
        .iter()
        .filter(|(name, server)| !server.disabled && fits(name))
        .filter_map(|(name, server)| Some((name.clone(), entry(name, server, program, agent)?)))
        .collect()
}

/// Whether the CLIs take `name` as a server's name, and it is not the name of Patchwork's own
/// server, which Patchwork's turns already have.
fn fits(name: &str) -> bool {
    name != OWN_SERVER
        && !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The entry for the server `name` in `agent`'s config, None when `agent` cannot safely take it.
fn entry(name: &str, server: &McpServer, program: &Path, agent: AgentKind) -> Option<Entry> {
    if server.command.is_some() {
        return Some(Entry {
            command: Some(program.display().to_string()),
            args: vec![LAUNCH_ARG.to_string(), name.to_string()],
            url: None,
            headers_helper: None,
        });
    }
    let url = server.url.clone()?;
    // Query strings and userinfo must never enter a provider's argv or export ledger.
    let parsed = url::Url::parse(&url).ok()?;
    if parsed.query().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    let headers_helper = if server.headers.is_empty() {
        None
    } else if capabilities(agent).export_headers {
        Some(format!("{} {HEADERS_ARG} {name}", quoted(program)))
    } else {
        // CLIs without an external header helper would require writing secret header values into
        // CLI arguments or plaintext configs; skip exporting them instead.
        return None;
    };
    Some(Entry {
        command: None,
        args: Vec::new(),
        url: Some(url),
        headers_helper,
    })
}

/// `path` as one word of a shell command.
fn quoted(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// The changes that take the CLI's `current` user servers to the `wanted` entries, with `owned`
/// the ones Patchwork wrote.
fn plan(
    current: &BTreeMap<String, McpServer>,
    wanted: &BTreeMap<String, Entry>,
    owned: &BTreeMap<String, String>,
) -> Vec<Step> {
    let ours =
        |name: &str, server: &McpServer| launched(server).is_some() || owned.contains_key(name);
    let mut steps = Vec::new();
    for (name, server) in current {
        if ours(name, server) && !wanted.contains_key(name) {
            steps.push(Step::Remove(name.clone()));
        }
    }
    for (name, entry) in wanted {
        match current.get(name) {
            None => steps.push(Step::Add(name.clone(), entry.clone())),
            // The user's own server of that name.
            Some(server) if !ours(name, server) => {
                log::info!(name:%; "the CLI's own MCP server {{name}} is kept in place of Patchwork's");
            }
            Some(server)
                if entry.matches(server) && owned.get(name) == Some(&entry.fingerprint()) => {}
            // Patchwork moved, or the server changed between command and URL.
            Some(_) => {
                steps.push(Step::Remove(name.clone()));
                steps.push(Step::Add(name.clone(), entry.clone()));
            }
        }
    }
    steps
}

/// Makes `step` with the CLI at `program`, and returns whether it was made.
fn apply(agent: AgentKind, program: &Path, step: &Step) -> bool {
    let (name, args) = match step {
        Step::Remove(name) => (name, remove_args(agent, name)),
        Step::Add(name, entry) => (name, add_args(agent, name, entry)),
    };
    let mut command = crate::core::provider::command_at(program);
    command.args(&args).stdin(std::process::Stdio::null());
    let cli = cli_key(agent);
    match command.output() {
        Ok(out) if out.status.success() => {
            if matches!(step, Step::Add(..)) {
                log::info!(cli:%, name:%; "the MCP server {{name}} is shared with {{cli}}");
            } else {
                log::info!(cli:%, name:%; "the MCP server {{name}} is no longer shared with {{cli}}");
            }
            true
        }
        Ok(out) => {
            let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
            log::warn!(cli:%, name:%, error:%; "could not change the MCP server {{name}} in {{cli}}: {{error}}");
            false
        }
        Err(e) => {
            log::warn!(cli:%, name:%, error:% = e; "could not run {{cli}} to change the MCP server {{name}}: {{error}}");
            false
        }
    }
}

fn remove_args(agent: AgentKind, name: &str) -> Vec<String> {
    match agent {
        AgentKind::Claude | AgentKind::Grok => {
            vec![
                "mcp".into(),
                "remove".into(),
                "-s".into(),
                "user".into(),
                name.into(),
            ]
        }
        _ => vec!["mcp".into(), "remove".into(), name.into()],
    }
}

fn add_args(agent: AgentKind, name: &str, entry: &Entry) -> Vec<String> {
    match agent {
        AgentKind::Claude => {
            let json = if let Some(url) = &entry.url {
                let mut json = json!({"type": "http", "url": url});
                if let Some(helper) = &entry.headers_helper {
                    json["headersHelper"] = helper.clone().into();
                }
                json
            } else {
                json!({"type": "stdio", "command": entry.command, "args": entry.args})
            };
            vec![
                "mcp".into(),
                "add-json".into(),
                "-s".into(),
                "user".into(),
                name.into(),
                json.to_string(),
            ]
        }
        AgentKind::Antigravity => {
            let mut args = vec!["mcp".into(), "add".into()];
            if let Some(url) = &entry.url {
                args.extend(["--type".into(), "http".into(), name.into(), url.clone()]);
            } else {
                args.extend(["--type".into(), "stdio".into(), name.into(), "--".into()]);
                args.extend(entry.command.clone());
                args.extend(entry.args.iter().cloned());
            }
            args
        }
        AgentKind::Grok => {
            let mut args = vec!["mcp".into(), "add".into(), "-s".into(), "user".into()];
            if let Some(url) = &entry.url {
                args.extend([
                    "--transport".into(),
                    "http".into(),
                    name.into(),
                    url.clone(),
                ]);
            } else {
                args.extend([
                    "--transport".into(),
                    "stdio".into(),
                    name.into(),
                    "--".into(),
                ]);
                args.extend(entry.command.clone());
                args.extend(entry.args.iter().cloned());
            }
            args
        }
        _ => {
            let mut args = vec!["mcp".into(), "add".into(), name.into()];
            if let Some(url) = &entry.url {
                args.extend(["--url".into(), url.clone()]);
            } else {
                args.push("--".into());
                args.extend(entry.command.clone());
                args.extend(entry.args.iter().cloned());
            }
            args
        }
    }
}
