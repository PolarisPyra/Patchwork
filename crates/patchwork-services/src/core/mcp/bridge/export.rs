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

// Rust guideline compliant 2026-11-29

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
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
    let _guard = REGISTERING.locked();
    SHARING.store(share, Ordering::Relaxed);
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
                claude_servers(&crate::core::provider::claude::settings_file(), &[])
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
        // An entry the user removed is no longer Patchwork's to track.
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

/// Passes a change to Patchwork's servers on to the CLIs, in the background, while they are
/// shared.
pub(crate) fn resync() {
    if SHARING.load(Ordering::Relaxed) {
        std::thread::spawn(|| register(true));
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
    let mut command = Command::new(program);
    command.args(&args).stdin(std::process::Stdio::null());
    if let Some(path) = crate::core::system::search_path() {
        command.env("PATH", path);
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "/apps/Patchwork.AppImage";

    fn command(cmd: &str) -> McpServer {
        McpServer {
            command: Some(cmd.into()),
            env: BTreeMap::from([("API_KEY".into(), String::new())]),
            ..McpServer::default()
        }
    }

    fn remote(url: &str, header: bool) -> McpServer {
        McpServer {
            url: Some(url.into()),
            headers: if header {
                BTreeMap::from([("Authorization".into(), String::new())])
            } else {
                BTreeMap::new()
            },
            ..McpServer::default()
        }
    }

    /// The server a CLI's config shows for `entry`.
    fn written(entry: &Entry) -> McpServer {
        McpServer {
            command: entry.command.clone(),
            args: entry.args.clone(),
            url: entry.url.clone(),
            ..McpServer::default()
        }
    }

    fn launcher(name: &str, program: &str) -> Entry {
        entry(name, &command("npx"), Path::new(program), AgentKind::Claude).unwrap()
    }

    #[test]
    fn a_command_server_starts_through_the_launcher() {
        let e = launcher("kicad", APP);
        assert_eq!(e.command.as_deref(), Some(APP));
        assert_eq!(e.args, [LAUNCH_ARG, "kicad"]);
        assert!(e.url.is_none());
    }

    #[test]
    fn a_url_server_is_written_as_its_url() {
        let plain = entry(
            "docs",
            &remote("https://x/mcp", false),
            Path::new(APP),
            AgentKind::Codex,
        );
        assert_eq!(plain.unwrap().url.as_deref(), Some("https://x/mcp"));
        let claude = entry(
            "docs",
            &remote("https://x/mcp", true),
            Path::new(APP),
            AgentKind::Claude,
        )
        .unwrap();
        assert_eq!(
            claude.headers_helper.as_deref(),
            Some("'/apps/Patchwork.AppImage' --mcp-headers docs")
        );
        // Codex cannot be given saved headers.
        assert!(
            entry(
                "docs",
                &remote("https://x/mcp", true),
                Path::new(APP),
                AgentKind::Codex
            )
            .is_none()
        );
    }

    #[test]
    fn off_and_unfit_servers_are_left_out() {
        let mut off = command("npx");
        off.disabled = true;
        let servers = BTreeMap::from([
            ("on".to_string(), command("npx")),
            ("off".to_string(), off),
            ("has space".to_string(), command("npx")),
            (OWN_SERVER.to_string(), command("npx")),
        ]);
        let names: Vec<_> = wanted(&servers, Path::new(APP), AgentKind::Claude)
            .into_keys()
            .collect();
        assert_eq!(names, ["on"]);
    }

    #[test]
    fn adds_what_the_cli_does_not_have() {
        let e = launcher("kicad", APP);
        let wanted = BTreeMap::from([("kicad".to_string(), e.clone())]);
        assert_eq!(
            plan(&BTreeMap::new(), &wanted, &BTreeMap::new()),
            [Step::Add("kicad".into(), e)]
        );
    }

    #[test]
    fn leaves_an_entry_that_is_as_written() {
        let e = launcher("kicad", APP);
        let current = BTreeMap::from([("kicad".to_string(), written(&e))]);
        let wanted = BTreeMap::from([("kicad".to_string(), e.clone())]);
        let owned = BTreeMap::from([("kicad".to_string(), e.fingerprint())]);
        assert!(plan(&current, &wanted, &owned).is_empty());
    }

    #[test]
    fn rewrites_an_entry_once_patchwork_moves() {
        let old = launcher("kicad", "/old/Patchwork.AppImage");
        let e = launcher("kicad", APP);
        let current = BTreeMap::from([("kicad".to_string(), written(&old))]);
        let wanted = BTreeMap::from([("kicad".to_string(), e.clone())]);
        // Another build's entry, which this ledger does not have.
        assert_eq!(
            plan(&current, &wanted, &BTreeMap::new()),
            [Step::Remove("kicad".into()), Step::Add("kicad".into(), e)]
        );
    }

    #[test]
    fn removes_its_entries_once_not_wanted() {
        let e = launcher("kicad", APP);
        let url = entry(
            "docs",
            &remote("https://x/mcp", false),
            Path::new(APP),
            AgentKind::Claude,
        )
        .unwrap();
        let current = BTreeMap::from([
            ("kicad".to_string(), written(&e)),
            ("docs".to_string(), written(&url)),
        ]);
        let owned = BTreeMap::from([("docs".to_string(), url.fingerprint())]);
        assert_eq!(
            plan(&current, &BTreeMap::new(), &owned),
            [Step::Remove("docs".into()), Step::Remove("kicad".into())]
        );
    }

    #[test]
    fn leaves_the_users_own_server_of_that_name() {
        let theirs = BTreeMap::from([("kicad".to_string(), command("uvx"))]);
        let wanted = BTreeMap::from([("kicad".to_string(), launcher("kicad", APP))]);
        assert!(plan(&theirs, &wanted, &BTreeMap::new()).is_empty());
        assert!(plan(&theirs, &BTreeMap::new(), &BTreeMap::new()).is_empty());
    }

    #[test]
    fn each_cli_gets_its_own_command() {
        let e = launcher("kicad", APP);
        let claude = add_args(AgentKind::Claude, "kicad", &e);
        assert_eq!(claude[..5], ["mcp", "add-json", "-s", "user", "kicad"]);
        let json: serde_json::Value = serde_json::from_str(&claude[5]).unwrap();
        assert_eq!(json["command"], APP);
        assert_eq!(json["args"], json!([LAUNCH_ARG, "kicad"]));
        assert_eq!(
            add_args(AgentKind::Codex, "kicad", &e),
            ["mcp", "add", "kicad", "--", APP, LAUNCH_ARG, "kicad"]
        );
        let url = entry(
            "docs",
            &remote("https://x/mcp", false),
            Path::new(APP),
            AgentKind::Codex,
        )
        .unwrap();
        assert_eq!(
            add_args(AgentKind::Codex, "docs", &url),
            ["mcp", "add", "docs", "--url", "https://x/mcp"]
        );
        assert_eq!(
            remove_args(AgentKind::Codex, "kicad"),
            ["mcp", "remove", "kicad"]
        );
        assert_eq!(
            remove_args(AgentKind::Claude, "kicad"),
            ["mcp", "remove", "-s", "user", "kicad"]
        );
    }

    /// The user servers `agent`'s config holds, by name.
    fn user_servers(agent: AgentKind) -> BTreeMap<String, McpServer> {
        let found = match agent {
            AgentKind::Claude => {
                claude_servers(&crate::core::provider::claude::settings_file(), &[])
            }
            _ => codex_servers(&crate::core::provider::codex::config_file(), &[]),
        };
        found
            .into_iter()
            .filter(|f| f.scope == "user")
            .map(|f| (f.name, f.server))
            .collect()
    }

    /// Syncs with the installed `claude` and `codex`, each pointed at a scratch config.
    ///
    /// Run it with `PATCHWORK_SYNC_TEST_DIR` set to an empty folder, `CLAUDE_CONFIG_DIR` and
    /// `CODEX_HOME` set to folders inside it, and `PATCHWORK_SHARE_MCP=1`; it refuses any other
    /// config, so it never changes the user's own.
    #[test]
    #[ignore = "runs the installed CLIs against a scratch config named in the environment"]
    fn syncs_with_the_installed_clis() {
        let root =
            PathBuf::from(std::env::var_os("PATCHWORK_SYNC_TEST_DIR").expect("a scratch folder"));
        for var in ["CLAUDE_CONFIG_DIR", "CODEX_HOME"] {
            let dir = PathBuf::from(std::env::var_os(var).expect(var));
            assert!(
                dir.starts_with(&root),
                "{var} must be inside the scratch folder"
            );
        }
        let config = root.join("config");
        let servers = config.join("mcp");
        std::fs::create_dir_all(&servers).unwrap();
        crate::core::system::files::dirs::init(crate::core::system::Dirs {
            config: config.clone(),
            state: root.join("state"),
            ..crate::core::system::Dirs::default()
        });
        crate::core::mcp::client::set_dir(&config);
        let write = |name: &str, server: serde_json::Value| {
            std::fs::write(servers.join(format!("{name}.json")), server.to_string()).unwrap();
        };
        write(
            "greet",
            json!({"command": "npx", "args": ["greet-server"], "env": {"KEY": ""}}),
        );
        write("docs", json!({"url": "https://example.com/mcp"}));
        write(
            "secure",
            json!({"url": "https://example.com/secure", "headers": {"Authorization": ""}}),
        );
        write("clash", json!({"command": "npx", "args": ["ours"]}));
        let program = launcher_program().unwrap().display().to_string();
        // The user's own server under a name Patchwork also has.
        let theirs = Entry {
            command: Some("uvx".into()),
            args: vec!["their-server".into()],
            url: None,
            headers_helper: None,
        };
        for agent in [AgentKind::Claude, AgentKind::Codex] {
            let cli =
                crate::core::system::find_program(cli_name(agent)).expect("the CLI is installed");
            assert!(apply(
                agent,
                &cli,
                &Step::Add("clash".into(), theirs.clone())
            ));
        }

        register(true);
        for agent in [AgentKind::Claude, AgentKind::Codex] {
            let found = user_servers(agent);
            let greet = &found["greet"];
            assert_eq!(greet.command.as_deref(), Some(program.as_str()));
            assert_eq!(greet.args, [LAUNCH_ARG, "greet"]);
            assert!(
                greet.env.is_empty(),
                "no saved value is written to the CLI's config"
            );
            assert_eq!(
                found["docs"].url.as_deref(),
                Some("https://example.com/mcp")
            );
            assert_eq!(
                found["clash"].args,
                ["their-server"],
                "the user's server is kept"
            );
            assert_eq!(found.contains_key("secure"), agent == AgentKind::Claude);
        }
        let claude =
            std::fs::read_to_string(crate::core::provider::claude::settings_file()).unwrap();
        let claude: serde_json::Value = serde_json::from_str(&claude).unwrap();
        assert_eq!(
            claude["mcpServers"]["secure"]["headersHelper"],
            format!("{} {HEADERS_ARG} secure", quoted(Path::new(&program)))
        );

        // A server removed in Patchwork leaves the CLIs at the next sync.
        std::fs::remove_file(servers.join("docs.json")).unwrap();
        register(true);
        for agent in [AgentKind::Claude, AgentKind::Codex] {
            assert!(!user_servers(agent).contains_key("docs"));
        }

        register(false);
        for agent in [AgentKind::Claude, AgentKind::Codex] {
            let names: Vec<_> = user_servers(agent).into_keys().collect();
            assert_eq!(names, ["clash"], "only the user's own server is left");
        }
    }

    #[test]
    fn a_path_with_a_quote_stays_one_word() {
        if cfg!(windows) {
            return;
        }
        assert_eq!(quoted(Path::new("/a b/it's")), r"'/a b/it'\''s'");
    }
}
