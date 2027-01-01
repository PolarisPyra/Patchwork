//! Locating `grok`, checking its version, and running its read-only diagnostics.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::platform::Error;
use crate::platform::files::paths::home_dir;
use crate::providers::core::cli_info::{self, InfoCommand};
use crate::providers::core::{AgentKind, CliInfo, command_at, find_binary, located_or};

use crate::providers::grok::probe::models;

/// The oldest Grok Build CLI whose ACP server, auth methods and session options Patchwork reads.
pub const MIN_VERSION: &str = "1.0.0";

/// The Grok Build CLI: the one the user chose, else `grok` on PATH or in standard Grok install
/// folders on Windows, macOS, and Linux.
#[must_use]
pub fn grok_bin() -> Option<PathBuf> {
    located_or(AgentKind::Grok, || {
        find_binary("grok").or_else(find_installed_grok)
    })
}

fn find_installed_grok() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(grok_home) = home() {
        dirs.push(grok_home.join("bin"));
    }
    if let Some(user_home) = home_dir() {
        let default_bin = user_home.join(".grok").join("bin");
        if !dirs.contains(&default_bin) {
            dirs.push(default_bin);
        }
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA")
    {
        let local = PathBuf::from(local);
        dirs.extend([
            local.join("grok").join("bin"),
            local.join("Programs").join("grok"),
            local.join("Programs").join("grok").join("bin"),
            local.join("Programs").join("Grok"),
            local.join("Programs").join("Grok").join("bin"),
            local.join("Microsoft").join("WinGet").join("Links"),
        ]);
    }
    let names: &[&str] = if cfg!(windows) {
        &["grok.exe", "grok.cmd", "grok.bat"]
    } else {
        &["grok"]
    };
    dirs.into_iter().find_map(|dir| {
        names
            .iter()
            .map(|name| dir.join(name))
            .find(|path| path.is_file())
    })
}

/// Builds a command for `grok` with its directory prepended to PATH.
///
/// # Errors
///
/// Returns an error when the Grok CLI is not installed.
pub(crate) fn grok_command() -> Result<Command, Error> {
    let bin = grok_bin().ok_or("The Grok CLI is not installed")?;
    Ok(command_at(&bin))
}

/// Builds a command for `grok` that reads and writes the profile in `profile` as `GROK_HOME`,
/// or the user's own `~/.grok` when None.
///
/// # Errors
///
/// Returns an error when the Grok CLI is not installed.
pub(crate) fn grok_command_in(profile: Option<&Path>) -> Result<Command, Error> {
    let mut cmd = grok_command()?;
    if let Some(profile) = profile {
        cmd.env("GROK_HOME", profile);
    }
    Ok(cmd)
}

/// `$GROK_HOME` when set (including from the user's login shell on macOS/Linux), else `~/.grok`,
/// where Grok keeps sessions, settings and its login.
#[must_use]
pub fn home() -> Option<PathBuf> {
    std::env::var_os("GROK_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| crate::platform::login_var("GROK_HOME").map(PathBuf::from))
        .or_else(|| home_dir().map(|home| home.join(".grok")))
}

/// Whether `version`, as `grok --version` prints it, is older than [`MIN_VERSION`].
///
/// A version that cannot be read is let through.
#[must_use]
pub fn is_older_than_minimum(version: &str) -> bool {
    let parts = |text: &str| -> Option<Vec<u32>> {
        let token = text
            .split_whitespace()
            .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))?;
        let number = token.trim_start_matches('v').split(['-', '+']).next()?;
        number.split('.').map(|part| part.parse().ok()).collect()
    };
    match (parts(version), parts(MIN_VERSION)) {
        (Some(have), Some(need)) => have < need,
        _ => false,
    }
}

/// The commands the Grok Details pane offers.
const INFO_COMMANDS: &[InfoCommand] = &[
    InfoCommand::Doctor,
    InfoCommand::McpList,
    InfoCommand::PluginList,
];

/// The CLI's path, version and models, for the Settings pane.
///
/// # Errors
///
/// Returns an error when the Grok CLI is not installed.
pub fn info() -> Result<CliInfo, Error> {
    let path = grok_bin().ok_or("The Grok CLI is not installed")?;
    let version = cli_info::version(&path);
    Ok(CliInfo {
        path: path.to_string_lossy().into_owned(),
        version,
        settings: Vec::new(),
        models: models(),
    })
}

/// Runs one of the read-only diagnostics commands. See `cli_info::command`.
///
/// # Errors
///
/// Returns an error when Grok has no such command, when its CLI is not installed, or when the
/// command fails or takes too long.
pub fn command(kind: InfoCommand) -> Result<String, Error> {
    cli_info::check("Grok", kind, INFO_COMMANDS)?;
    let binary = grok_bin().ok_or("The Grok CLI is not installed")?;
    cli_info::command(&binary, kind)
}
