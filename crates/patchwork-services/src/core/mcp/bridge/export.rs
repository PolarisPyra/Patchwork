//! Patchwork's MCP servers in Claude Code's and Codex's own user config, so a `claude` or `codex`
//! started outside Patchwork has them too, each under its own name.
//!
//! A server that runs as a command is written as Patchwork's binary with the launcher's argument
//! and the server's name (see `launch.rs`), which starts it with the values Patchwork saved for
//! it. None of those values, and nothing else about the command, is written to the CLI's config,
//! so a change to the server needs no change there. A server at a URL is written as its URL, and
//! the CLI signs in to it itself; Claude Code also gets Patchwork's launcher as its
//! `headersHelper` for the server's saved headers. Codex has no such helper, so a URL server with
//! headers is left out of it.
//!
//! Entries are added and removed with the CLI's own `mcp add` and `mcp remove` commands, which
//! keep the rest of its config as it was. An entry is Patchwork's when it starts the launcher, or
//! when the ledger in the state folder says Patchwork wrote it; any other server of the same name
//! is the user's, and is left alone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use serde_json::json;

use super::clis::{claude_servers, codex_servers};
use super::launch::{HEADERS_ARG, LAUNCH_ARG, launched};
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

/// Writes Patchwork's enabled servers into Claude Code's and Codex's user config when `share`
/// is set, and takes them out when not. A CLI that is not installed is skipped.
///
/// Runs the CLIs' own commands, so it takes a few seconds; call it off the main thread. A debug
/// build changes nothing unless `PATCHWORK_SHARE_MCP` is set, so it leaves the entries the
/// released app wrote pointing at the released app.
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
    for agent in [AgentKind::Claude, AgentKind::Codex] {
        let Ok(cli) = crate::core::provider::agent_binary(agent) else {
            continue;
        };
        let found = match agent {
            AgentKind::Claude => {
                claude_servers(&crate::core::provider::claude::settings_file(), &[], false)
            }
            _ => codex_servers(&crate::core::provider::codex::config_file(), &[]),
        };
        let current: BTreeMap<String, McpServer> = found
            .into_iter()
            .filter(|f| f.scope == "user")
            .map(|f| (f.name, f.server))
            .collect();
        let wanted = wanted(&servers, &program, agent);
        let owned = ledger.entry(cli_name(agent).to_string()).or_default();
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

/// The entry for the server `name` in `agent`'s config, None when `agent` cannot take it.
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
    let headers_helper = if server.headers.is_empty() {
        None
    } else if agent == AgentKind::Claude {
        Some(format!("{} {HEADERS_ARG} {name}", quoted(program)))
    } else {
        // Codex reads headers only from its own config or the environment.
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
            // Patchwork moved, or the server changed from a command to a URL.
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
    let cli = cli_name(agent);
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

/// The CLI's program name.
fn cli_name(agent: AgentKind) -> &'static str {
    if agent == AgentKind::Claude {
        "claude"
    } else {
        "codex"
    }
}

fn remove_args(agent: AgentKind, name: &str) -> Vec<String> {
    let mut args = vec!["mcp".to_string(), "remove".into()];
    if agent == AgentKind::Claude {
        args.extend(["-s".into(), "user".into()]);
    }
    args.push(name.into());
    args
}

fn add_args(agent: AgentKind, name: &str, entry: &Entry) -> Vec<String> {
    if agent == AgentKind::Claude {
        let json = if let Some(url) = &entry.url {
            let mut json = json!({"type": "http", "url": url});
            if let Some(helper) = &entry.headers_helper {
                json["headersHelper"] = helper.clone().into();
            }
            json
        } else {
            json!({"type": "stdio", "command": entry.command, "args": entry.args})
        };
        return vec![
            "mcp".into(),
            "add-json".into(),
            "-s".into(),
            "user".into(),
            name.into(),
            json.to_string(),
        ];
    }
    let mut args = vec!["mcp".to_string(), "add".into(), name.into()];
    if let Some(url) = &entry.url {
        args.extend(["--url".into(), url.clone()]);
    } else {
        args.push("--".into());
        args.extend(entry.command.clone());
        args.extend(entry.args.iter().cloned());
    }
    args
}
