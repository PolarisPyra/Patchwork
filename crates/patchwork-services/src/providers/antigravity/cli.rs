//! Locating `agy`, checking its version, and running its read-only diagnostics.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::providers::core::cli_info::{self, InfoCommand};
use crate::providers::core::{AgentKind, CliInfo, command_at, find_binary, located_or};
use crate::platform::Error;
use crate::platform::files::paths::home_dir;

use crate::providers::antigravity::models::models;

/// The Antigravity CLI: the one the user located, else `agy` on PATH or default install folders.
#[must_use]
pub fn antigravity_bin() -> Option<PathBuf> {
    located_or(AgentKind::Antigravity, || {
        find_binary("agy").or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .filter(|_| cfg!(windows))
                .map(|d| PathBuf::from(d).join(r"agy\bin\agy.exe"))
                .filter(|p| p.is_file())
        })
    })
}

/// Builds a command for `agy` with its directory prepended to PATH.
pub(crate) fn agy_command() -> Result<Command, Error> {
    let bin = antigravity_bin().ok_or("Antigravity CLI is not installed")?;
    Ok(command_at(&bin))
}

/// The CLI's switch to its own file token storage instead of the operating system keyring.
///
/// Added accounts each keep their own Antigravity CLI profile (a home folder and its `.gemini`
/// directory). Antigravity documents file-backed OAuth credential storage for hosts without a
/// usable keyring (headless hosts, SSH), and this switch selects it explicitly so each profile's
/// sign-in stays inside its own profile folder. The CLI still owns and writes the credential;
/// Patchwork never reads it.
pub(crate) const FORCE_FILE_TOKEN_STORAGE: &str = "AGY_CLI_FORCE_FILE_TOKEN_STORAGE";

/// `~/.gemini`, where Antigravity and the earlier Gemini CLI save sessions and config.
#[must_use]
pub fn home() -> Option<PathBuf> {
    home_dir().map(|h| h.join(".gemini"))
}

/// The `.gemini` folder of an added account's profile, which holds that profile's config,
/// sessions and CLI token file.
#[must_use]
pub(crate) fn profile_gemini_dir(profile: &Path) -> PathBuf {
    profile.join(".gemini")
}

/// Builds a command for `agy acp` on an added account's profile: the CLI uses its file token
/// storage, and callers pass `--gemini-dir` for the profile's `.gemini` folder. None is the
/// user's own `~/.gemini` with the unified keyring sign-in.
///
/// # Errors
///
/// Returns an error when the Antigravity CLI is not installed.
pub(crate) fn agy_acp_command(profile: Option<&Path>) -> Result<Command, Error> {
    let mut cmd = agy_command()?;
    if profile.is_some() {
        cmd.env(FORCE_FILE_TOKEN_STORAGE, "1");
    }
    Ok(cmd)
}

/// Builds a command for `agy` that reads and writes the profile in `profile` as its home, using
/// the CLI's own file token storage rather than the shared OS keyring. None is the user's own
/// `~/.gemini` with the unified keyring sign-in.
///
/// # Errors
///
/// Returns an error when the Antigravity CLI is not installed.
pub(crate) fn agy_profile_command(profile: Option<&Path>) -> Result<Command, Error> {
    let mut cmd = agy_command()?;
    if let Some(profile) = profile {
        cmd.env("HOME", profile)
            .env("USERPROFILE", profile)
            .env(FORCE_FILE_TOKEN_STORAGE, "1");
    }
    Ok(cmd)
}

/// The oldest agy whose ACP server reports the settings, modes and updates Patchwork reads.
pub const MIN_VERSION: &str = "1.5.0";

/// Whether `version`, as `agy --version` prints it, is older than `MIN_VERSION`.
///
/// A version that cannot be read is let through.
#[must_use]
pub fn is_older_than_minimum(version: &str) -> bool {
    let parts = |text: &str| -> Option<Vec<u32>> {
        let number = text.split_whitespace().next()?.trim_start_matches('v');
        let number = number.split(['-', '+']).next()?;
        number.split('.').map(|part| part.parse().ok()).collect()
    };
    match (parts(version), parts(MIN_VERSION)) {
        (Some(have), Some(need)) => have < need,
        _ => false,
    }
}

/// The commands the Antigravity pane offers. It has no flags and no `doctor`.
const INFO_COMMANDS: &[InfoCommand] = &[
    InfoCommand::McpList,
    InfoCommand::PluginList,
    InfoCommand::Changelog,
];

/// The CLI's path, version and models, for the Settings pane.
///
/// # Errors
///
/// Returns an error when the Antigravity CLI is not installed.
pub fn info() -> Result<CliInfo, Error> {
    let path = antigravity_bin().ok_or("The Antigravity CLI is not installed")?;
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
/// Returns an error when Antigravity has no such command, when its CLI is not installed, or when
/// the command fails or takes too long.
pub fn command(kind: InfoCommand) -> Result<String, Error> {
    cli_info::check("Antigravity", kind, INFO_COMMANDS)?;
    let binary = antigravity_bin().ok_or("The Antigravity CLI is not installed")?;
    cli_info::command(&binary, kind)
}
