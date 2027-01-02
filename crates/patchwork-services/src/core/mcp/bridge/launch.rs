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

use std::collections::BTreeMap;
use std::path::Path;

use crate::core::mcp::client::{McpServer, read_config, resolved, set_dir};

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
    let mut cmd = crate::core::provider::launch_command(command.trim());
    cmd.args(&server.args).envs(&server.env);
    if let Some(cwd) = server
        .cwd
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        cmd.current_dir(cwd);
    }
    #[cfg(unix)]
    {
        let e = std::os::unix::process::CommandExt::exec(&mut cmd);
        eprintln!("Could not start {name} ({command}): {e}");
        1
    }
    #[cfg(not(unix))]
    match crate::platform::processes::tied::spawn(&mut cmd) {
        Ok(mut child) => match child.wait() {
            Ok(status) => status.code().unwrap_or(1),
            Err(e) => {
                eprintln!("Could not wait for {name} ({command}): {e}");
                1
            }
        },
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
    let folders = crate::core::system::Dirs::new(&config, &data, &cache);
    crate::core::system::files::dirs::init(folders.clone());
    crate::core::provider::api::init(&folders.config);
    set_dir(&folders.config);
    // A vault opened where there is no database would be a new one, made by a helper.
    if has_database(&folders.data) {
        // Only a key Patchwork itself kept opens a vault with a password here.
        crate::core::vault::open(&folders.data, &folders.config, true);
    }
    true
}

fn has_database(data: &Path) -> bool {
    data.join(crate::core::persistence::DB_FILE).is_file()
}
