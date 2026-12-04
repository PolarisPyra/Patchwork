//! Signing Claude Code or Codex in to one of its MCP servers, and out again, with the CLI's own
//! `mcp login` and `mcp logout`.
//!
//! The CLI opens the server's sign-in page in the browser and waits on this computer for the
//! page to hand the sign-in back, then keeps it where the CLI's own runs find it. Claude Code's
//! `mcp login` will not start without a terminal, so it runs in a pseudo-terminal of its own,
//! which nobody types into: a sign-in that is not finished in the browser is stopped after
//! [`SIGN_IN_TIMEOUT`], or when the user cancels it.

// Rust guideline compliant 2026-11-29

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{ChildKiller, CommandBuilder, PtySize, native_pty_system};

use super::clis::{Found, claude_servers, codex_servers};
use crate::core::Error;
use crate::core::projects::Project;
use crate::core::provider::AgentKind;
use crate::core::system::Locked;

/// How long a sign-in waits for the user to finish it in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// How often a sign-in checks whether the CLI has finished.
const SIGN_IN_POLL: Duration = Duration::from_millis(250);

/// How much of the CLI's last output a failed sign-in keeps, to say why.
const OUTPUT_TAIL: usize = 4096;

/// The sign-ins running, by CLI and server name, each with what stops it.
type Running = BTreeMap<(&'static str, String), Box<dyn ChildKiller + Send + Sync>>;
static RUNNING: Mutex<Running> = Mutex::new(BTreeMap::new());

/// Signs `agent` in to its server with this key, and returns once the user has finished in the
/// browser.
///
/// # Errors
///
/// Returns an error when the server is no longer in the CLI's config or is not at a URL, the CLI
/// is not installed or cannot start, the user cancels or takes longer than five minutes, or the
/// CLI says the sign-in failed.
pub fn sign_in(agent: AgentKind, key: &str, projects: &[Project]) -> Result<(), Error> {
    let (name, folder) = target(agent, key, projects)?;
    let program = program(agent)?;
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 40,
            cols: 200,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("Could not open a terminal for {}: {e}", cli_name(agent)))?;
    let mut cmd = CommandBuilder::new(&program);
    cmd.args(["mcp", "login", name.as_str()]);
    cmd.cwd(folder);
    if let Some(path) = crate::core::system::search_path() {
        cmd.env("PATH", path);
    }
    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("Could not start {}: {e}", cli_name(agent)))?;
    // The CLI's side closes with the CLI, which ends the reads below.
    drop(pair.slave);
    let output = Arc::new(Mutex::new(Vec::new()));
    if let Ok(mut reader) = pair.master.try_clone_reader() {
        let output = Arc::clone(&output);
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut kept = output.locked();
                kept.extend_from_slice(&buf[..n]);
                let over = kept.len().saturating_sub(OUTPUT_TAIL);
                kept.drain(..over);
            }
        });
    }
    let id = (cli_name(agent), name.clone());
    RUNNING.locked().insert(id.clone(), child.clone_killer());
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < SIGN_IN_TIMEOUT => std::thread::sleep(SIGN_IN_POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let cancelled = RUNNING.locked().remove(&id).is_none();
    // The terminal stays open until the CLI has ended, so it is not cut off mid-write.
    drop(pair.master);
    match status {
        Some(status) if status.success() => {
            log::info!(cli:% = cli_name(agent), name:%; "{{cli}} signed in to the MCP server {{name}}");
            Ok(())
        }
        _ if cancelled => Err("The sign-in was cancelled".into()),
        None => Err("The sign-in was not finished in the browser within five minutes".into()),
        Some(_) => {
            let text = String::from_utf8_lossy(&output.locked()).into_owned();
            let reason = failure(&text).unwrap_or("the CLI gave no reason".into());
            log::warn!(cli:% = cli_name(agent), name:%, reason:%; "{{cli}} could not sign in to the MCP server {{name}}: {{reason}}");
            Err(format!("Could not sign in to {name}: {reason}").into())
        }
    }
}

/// Stops the sign-in of `agent` to its server with this key, if one is running.
pub fn cancel_sign_in(agent: AgentKind, key: &str, projects: &[Project]) {
    let Ok((name, _)) = target(agent, key, projects) else {
        return;
    };
    if let Some(mut killer) = RUNNING.locked().remove(&(cli_name(agent), name)) {
        let _ = killer.kill();
    }
}

/// Signs `agent` out of its server with this key, dropping the sign-in the CLI keeps.
///
/// # Errors
///
/// Returns an error when the server is no longer in the CLI's config, the CLI is not installed or
/// cannot start, or it says the sign-out failed.
pub fn sign_out(agent: AgentKind, key: &str, projects: &[Project]) -> Result<(), Error> {
    let (name, folder) = target(agent, key, projects)?;
    let mut cmd = std::process::Command::new(program(agent)?);
    cmd.args(["mcp", "logout", name.as_str()])
        .current_dir(folder)
        .stdin(std::process::Stdio::null());
    if let Some(path) = crate::core::system::search_path() {
        cmd.env("PATH", path);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Could not start {}: {e}", cli_name(agent)))?;
    if out.status.success() {
        log::info!(cli:% = cli_name(agent), name:%; "{{cli}} signed out of the MCP server {{name}}");
        return Ok(());
    }
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let reason = failure(&text).unwrap_or("the CLI gave no reason".into());
    Err(format!("Could not sign out of {name}: {reason}").into())
}

/// The name `agent` knows its server with this key by, and the folder to run the CLI in: the
/// project's for a project's server, so the CLI finds it, else the home folder.
fn target(agent: AgentKind, key: &str, projects: &[Project]) -> Result<(String, PathBuf), Error> {
    let found: Vec<Found> = match agent {
        AgentKind::Claude => {
            claude_servers(&crate::core::provider::claude::settings_file(), projects)
        }
        AgentKind::Codex => codex_servers(&crate::core::provider::codex::config_file(), projects),
        _ => Vec::new(),
    };
    let found = found
        .into_iter()
        .find(|f| crate::core::mcp::identity(&f.server) == key)
        .ok_or("That server is no longer in the CLI's config")?;
    if found.server.url.is_none() {
        return Err(format!("{} runs as a command, which has no sign-in", found.name).into());
    }
    let folder = found
        .project
        .as_ref()
        .and_then(|name| projects.iter().find(|p| &p.name == name))
        .map(|p| PathBuf::from(&p.path))
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| Path::new("/").to_path_buf());
    Ok((found.name, folder))
}

/// The CLI's program, from the PATH.
fn program(agent: AgentKind) -> Result<PathBuf, Error> {
    crate::core::system::find_program(cli_name(agent))
        .ok_or_else(|| format!("{} is not installed", cli_name(agent)).into())
}

fn cli_name(agent: AgentKind) -> &'static str {
    if agent == AgentKind::Claude {
        "claude"
    } else {
        "codex"
    }
}

/// The line of the CLI's output that says why it failed: the last that is not a prompt, a link or
/// a progress note, with the terminal's escape codes taken out.
fn failure(output: &str) -> Option<String> {
    let plain = strip_escapes(output);
    plain
        .lines()
        .map(str::trim)
        .rfind(|line| {
            !line.is_empty()
                && !line.starts_with("http")
                && !line.ends_with("to cancel)")
                && !line.starts_with("Or paste")
                && !line.starts_with("Starting authentication")
                && !line.starts_with("If the browser")
                && !line.starts_with("Visit this URL")
        })
        .map(String::from)
}

/// `text` without the terminal's escape sequences: colors, cursor moves and links.
fn strip_escapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if c != '\r' {
                out.push(c);
            }
            continue;
        }
        match chars.next() {
            // A control sequence ends at its first letter or similar.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // An operating system command, such as a link, ends at BEL or ESC \.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_links_are_taken_out() {
        let text = "\u{1b}[33mWarn\u{1b}[0m \u{1b}]8;;https://x\u{7}link\u{1b}]8;;\u{1b}\\ end\r\n";
        assert_eq!(strip_escapes(text), "Warn link end\n");
    }

    #[test]
    fn the_reason_is_the_last_line_that_says_something() {
        let output = "Starting authentication for \"docs\"…\r\n\
            Couldn't complete authentication for \"docs\": the server refused.\r\n\
            Visit this URL to authorize:\r\n  https://auth.example/authorize?x=1\r\n\r\n\
            Waiting for authorization… (^C to cancel)\r\n\u{1b}[1G\u{1b}[0JOr paste the redirect URL here: ";
        assert_eq!(
            failure(output).as_deref(),
            Some("Couldn't complete authentication for \"docs\": the server refused.")
        );
        assert_eq!(failure("Waiting for authorization… (^C to cancel)\n"), None);
    }

    /// Starts a real sign-in with the installed Claude Code to the server named in
    /// `PATCHWORK_SIGN_IN_TEST`, and cancels it while it waits on the browser. Set `BROWSER` to a
    /// program that does nothing to keep a browser from opening.
    #[test]
    #[ignore = "runs the installed Claude Code"]
    fn a_sign_in_waits_on_the_browser_until_cancelled() {
        let name = std::env::var("PATCHWORK_SIGN_IN_TEST").unwrap();
        let server = claude_servers(&crate::core::provider::claude::settings_file(), &[])
            .into_iter()
            .find(|f| f.name == name)
            .unwrap()
            .server;
        let key = crate::core::mcp::identity(&server);
        let waiting = std::thread::spawn({
            let key = key.clone();
            move || sign_in(AgentKind::Claude, &key, &[])
        });
        std::thread::sleep(Duration::from_secs(5));
        assert!(
            !waiting.is_finished(),
            "the CLI should still be waiting on the browser"
        );
        cancel_sign_in(AgentKind::Claude, &key, &[]);
        let out = waiting.join().unwrap();
        assert_eq!(out.unwrap_err().to_string(), "The sign-in was cancelled");
    }
}
