//! Starts one of Patchwork's MCP servers for a CLI started outside Patchwork, with the values
//! Patchwork saved for it.
//!
//! The entry `export` writes into Claude Code's and Codex's own config starts Patchwork's binary
//! with [`LAUNCH_ARG`] and the server's name. That process reads the server's file in `mcp/`,
//! fills in the values its file leaves empty from Patchwork's vault, and then becomes the server:
//! on Unix it replaces itself with the server's command, so the CLI talks to the server directly.
//! Patchwork does not need to be running, but a vault with a password must be one that never locks,
//! so its key is kept where this process can read it.
//!
//! [`HEADERS_ARG`] prints a URL server's headers instead, for Claude Code's `headersHelper`.

// Rust guideline compliant 2026-11-29

use std::collections::BTreeMap;
use std::path::Path;

use super::{McpServer, read_config, resolved};

/// The argument that starts a server of Patchwork's in its place: `--mcp-launch <name>`.
pub const LAUNCH_ARG: &str = "--mcp-launch";

/// The argument that prints a URL server's headers as JSON: `--mcp-headers <name>`.
pub const HEADERS_ARG: &str = "--mcp-headers";

/// The name of Patchwork's server an entry in a CLI's config launches, if it is a launcher entry.
pub(crate) fn launched(server: &McpServer) -> Option<&str> {
    match server.args.as_slice() {
        [arg, name] if arg == LAUNCH_ARG => Some(name),
        _ => None,
    }
}

/// The server of `ours` that the CLI's entry `name` is Patchwork's entry for, with its name.
///
/// That is a launcher entry, or a URL entry under the name of Patchwork's server at that URL.
pub(super) fn patchwork_server<'a>(
    name: &str,
    entry: &McpServer,
    ours: &'a BTreeMap<String, McpServer>,
) -> Option<(&'a String, &'a McpServer)> {
    if let Some(launched) = launched(entry) {
        return ours.get_key_value(launched);
    }
    ours.get_key_value(name)
        .filter(|(_, server)| entry.url.is_some() && server.url == entry.url)
}

/// Starts the server named by the next argument in this process's place, and returns an exit
/// code when it cannot.
///
/// On Unix the server replaces this process, so this returns only on a failure. Elsewhere the
/// server runs as a child with this process's input and output, and its exit code is returned.
#[expect(
    clippy::print_stderr,
    reason = "a CLI runs this as a program of its own and shows its stderr; it has no log"
)]
#[must_use]
pub fn run_launch() -> i32 {
    let (name, server) = match server_from_args(LAUNCH_ARG) {
        Ok(server) => server,
        Err(code) => return code,
    };
    let Some(command) = server.command.as_deref() else {
        eprintln!("{name} is a URL server; the CLI connects to it without Patchwork.");
        return 1;
    };
    let mut cmd = crate::provider::user_command(command.trim());
    cmd.args(&server.args).envs(&server.env);
    #[cfg(unix)]
    {
        let e = std::os::unix::process::CommandExt::exec(&mut cmd);
        eprintln!("Could not start {name} ({command}): {e}");
        1
    }
    #[cfg(not(unix))]
    match cmd.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(e) => {
            eprintln!("Could not start {name} ({command}): {e}");
            1
        }
    }
}

/// Prints the headers of the URL server named by the next argument as a JSON object, and
/// returns the exit code.
#[expect(
    clippy::print_stderr,
    clippy::print_stdout,
    reason = "Claude Code runs this as its headersHelper, reads its stdout and shows its stderr"
)]
#[must_use]
pub fn run_headers() -> i32 {
    let (name, server) = match server_from_args(HEADERS_ARG) {
        Ok(server) => server,
        Err(code) => return code,
    };
    match serde_json::to_string(&server.headers) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(e) => {
            eprintln!("Could not write the headers of {name}: {e}");
            1
        }
    }
}

/// The server the argument after `arg` names, with its saved values filled in, or the exit code
/// to end with after saying why there is none.
#[expect(
    clippy::print_stderr,
    reason = "a CLI runs this as a program of its own and shows its stderr; it has no log"
)]
fn server_from_args(arg: &str) -> Result<(String, McpServer), i32> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let [name] = args.as_slice() else {
        eprintln!("Usage: {arg} <server>");
        return Err(2);
    };
    if !open_headless() {
        eprintln!("Patchwork could not find the folders it keeps its data in.");
        return Err(1);
    }
    let Some(server) = read_config().mcp_servers.remove(name) else {
        eprintln!("Patchwork has no MCP server named {name}; it may have been removed or renamed.");
        return Err(1);
    };
    if server.disabled {
        eprintln!("The MCP server {name} is turned off in Patchwork.");
        return Err(1);
    }
    let server = resolved(name, &server);
    let missing = missing_values(&server);
    if !missing.is_empty() {
        eprintln!(
            "The MCP server {name} needs {}, which Patchwork keeps in its vault, and the vault \
             could not be read. Open Patchwork and unlock its vault, or set it never to lock, \
             then start this again.",
            missing.join(", ")
        );
        return Err(1);
    }
    Ok((name.clone(), server))
}

/// The environment variables and headers still without a value.
fn missing_values(server: &McpServer) -> Vec<String> {
    let empty = |values: &BTreeMap<String, String>| {
        values
            .iter()
            .filter(|(_, v)| v.is_empty())
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>()
    };
    let mut missing = empty(&server.env);
    missing.extend(empty(&server.headers));
    missing
}

/// The file the app listening for this computer's agents names itself in, for a process that isn't
/// the app.
pub(crate) fn relay_path() -> Option<std::path::PathBuf> {
    let folders = crate::system::Dirs::new(
        &dirs::config_dir()?,
        &dirs::data_local_dir()?,
        &dirs::cache_dir()?,
    );
    Some(folders.state.join(super::relay::RELAY_FILE))
}

/// Sets up what reading a server and its saved values needs, without the rest of Patchwork:
/// its folders, and its vault when it can open without the user. `false` without the folders.
fn open_headless() -> bool {
    let (Some(config), Some(data), Some(cache)) = (
        dirs::config_dir(),
        dirs::data_local_dir(),
        dirs::cache_dir(),
    ) else {
        return false;
    };
    let folders = crate::system::Dirs::new(&config, &data, &cache);
    crate::system::files::dirs::init(folders.clone());
    crate::provider::api::init(&folders.config);
    super::config::set_dir(&folders.config);
    // A vault opened where there is no database would be a new one, made by a helper.
    if has_database(&folders.data) {
        // Only a key Patchwork itself kept opens a vault with a password here.
        crate::vault::open(&folders.data, &folders.config, true);
    }
    true
}

fn has_database(data: &Path) -> bool {
    data.join(crate::persistence::DB_FILE).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_entry_names_its_server() {
        let entry = McpServer {
            command: Some("/apps/Patchwork.AppImage".into()),
            args: vec![LAUNCH_ARG.into(), "kicad".into()],
            ..McpServer::default()
        };
        assert_eq!(launched(&entry), Some("kicad"));
    }

    #[test]
    fn other_servers_are_not_launcher_entries() {
        let theirs = McpServer {
            command: Some("npx".into()),
            args: vec!["kicad".into()],
            ..McpServer::default()
        };
        assert_eq!(launched(&theirs), None);
        let more = McpServer {
            args: vec![LAUNCH_ARG.into(), "kicad".into(), "extra".into()],
            ..McpServer::default()
        };
        assert_eq!(launched(&more), None);
    }

    #[test]
    fn patchworks_entries_are_matched_to_its_servers() {
        let kicad = McpServer {
            command: Some("uvx".into()),
            ..McpServer::default()
        };
        let docs = McpServer {
            url: Some("https://x/mcp".into()),
            headers: BTreeMap::from([("Authorization".into(), String::new())]),
            ..McpServer::default()
        };
        let ours = BTreeMap::from([("kicad".to_string(), kicad), ("docs".to_string(), docs)]);
        let launcher = McpServer {
            command: Some("/apps/Patchwork.AppImage".into()),
            args: vec![LAUNCH_ARG.into(), "kicad".into()],
            ..McpServer::default()
        };
        let name =
            |n: &str, entry: &McpServer| patchwork_server(n, entry, &ours).map(|(n, _)| n.clone());
        assert_eq!(name("kicad", &launcher).as_deref(), Some("kicad"));
        let url = McpServer {
            url: Some("https://x/mcp".into()),
            ..McpServer::default()
        };
        assert_eq!(name("docs", &url).as_deref(), Some("docs"));
        // The same URL under another name, and another URL under the name, are the user's.
        assert_eq!(name("other", &url), None);
        let elsewhere = McpServer {
            url: Some("https://y/mcp".into()),
            ..McpServer::default()
        };
        assert_eq!(name("docs", &elsewhere), None);
        let theirs = McpServer {
            command: Some("uvx".into()),
            ..McpServer::default()
        };
        assert_eq!(name("kicad", &theirs), None);
    }

    #[test]
    fn values_the_vault_did_not_fill_are_missing() {
        let server = McpServer {
            env: BTreeMap::from([("KEY".into(), String::new()), ("MODE".into(), "x".into())]),
            headers: BTreeMap::from([("Authorization".into(), String::new())]),
            ..McpServer::default()
        };
        assert_eq!(missing_values(&server), ["KEY", "Authorization"]);
        assert!(missing_values(&McpServer::default()).is_empty());
    }
}
