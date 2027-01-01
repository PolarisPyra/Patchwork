//! Finding agent CLIs and building commands to launch them.
//!
//! Uses user-configured paths, the PATH the user's shell sets up, and common install directories.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use crate::platform::Locked;
use crate::platform::files::paths::home_dir;

use crate::providers::core::{AgentKind, ShellChoice};

/// Agent CLIs the user located by hand, mirrored from the settings.
static AGENT_PATHS: Mutex<Vec<(AgentKind, PathBuf)>> = Mutex::new(Vec::new());

/// Called whenever the settings are loaded or saved.
pub fn set_agent_paths(paths: &HashMap<AgentKind, String>) {
    *AGENT_PATHS.locked() = paths
        .iter()
        .map(|(kind, path)| (*kind, PathBuf::from(path.trim())))
        .filter(|(_, path)| !path.as_os_str().is_empty())
        .collect();
}

/// The path the user explicitly configured for `kind`, if any.
#[must_use]
pub fn located(kind: AgentKind) -> Option<PathBuf> {
    AGENT_PATHS
        .locked()
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, path)| path.clone())
}

/// The CLI the user located for `kind`, else what `search` finds.
///
/// A located path is used alone, so a missing file reads as not installed rather than falling back
/// to another copy.
pub fn located_or(kind: AgentKind, search: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    match located(kind) {
        Some(path) => path.is_file().then_some(path),
        None => search(),
    }
}

/// Directories searched when `which` cannot find the agent CLI on PATH.
fn fallback_dirs() -> Vec<PathBuf> {
    let home = home_dir().unwrap_or_default();
    let mut dirs: Vec<PathBuf> = [(".local", "bin"), (".cargo", "bin"), (".bun", "bin")]
        .iter()
        .map(|(a, b)| home.join(a).join(b))
        .collect();
    if !cfg!(windows) {
        dirs.push(home.join("bin"));
        dirs.extend(["/usr/local/bin", "/opt/homebrew/bin"].map(PathBuf::from));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("npm"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = PathBuf::from(local);
        dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
        dirs.push(
            local
                .join("Programs")
                .join("OpenAI")
                .join("Codex")
                .join("bin"),
        );
        if let Ok(entries) = std::fs::read_dir(local.join("OpenAI").join("Codex").join("bin")) {
            let mut bins: Vec<_> = entries
                .flatten()
                .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
                .collect();
            bins.sort_by_key(|a| std::cmp::Reverse(a.0));
            dirs.extend(bins.into_iter().map(|(_, path)| path));
        }
    }
    if let Ok(entries) = std::fs::read_dir(home.join(".nvm").join("versions").join("node")) {
        let mut nvm: Vec<PathBuf> = entries.flatten().map(|e| e.path().join("bin")).collect();
        nvm.sort_by(|a, b| {
            let ver = |p: &Path| {
                p.parent()
                    .and_then(|v| v.file_name())
                    .and_then(|n| n.to_str())
                    .map(|s| {
                        s.trim_start_matches('v')
                            .split('.')
                            .filter_map(|part| part.parse::<u64>().ok())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            };
            ver(b).cmp(&ver(a))
        });
        dirs.extend(nvm);
    }
    dirs
}

/// `name` on the PATH the user's shell sets up, else in the usual install folders.
#[must_use]
pub fn find_binary(name: &str) -> Option<PathBuf> {
    crate::platform::find_program(name).or_else(|| {
        let exts: &[&str] = if cfg!(windows) {
            &["exe", "cmd", "bat"]
        } else {
            &[""]
        };
        fallback_dirs().into_iter().find_map(|d| {
            exts.iter()
                .map(|ext| {
                    if ext.is_empty() {
                        d.join(name)
                    } else {
                        d.join(format!("{name}.{ext}"))
                    }
                })
                .find(|p| p.is_file())
        })
    })
}

/// A command for the agent CLI at `bin`, with its directory prepended to PATH.
#[must_use]
pub fn command_at(bin: &Path) -> Command {
    let mut cmd = program_command(bin);
    if let Some(dir) = bin.parent() {
        let mut paths = vec![dir.to_path_buf()];
        paths.extend(
            crate::platform::search_path()
                .iter()
                .flat_map(std::env::split_paths),
        );
        if let Ok(joined) = std::env::join_paths(paths) {
            cmd.env("PATH", joined);
        }
    }
    cmd
}

/// A command for the program at `bin`, past the npm shim when it is one.
fn program_command(bin: &Path) -> Command {
    match unwrap_cmd_shim(bin) {
        Some((program, script)) => {
            let mut cmd = crate::platform::host_command(program);
            cmd.args(script);
            cmd
        }
        None => crate::platform::host_command(bin),
    }
}

/// Shims already warned about, so a launch says it once for each.
static WARNED_SHIMS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// What an npm `.cmd` shim on Windows starts: node with the CLI's script, or a native binary.
fn unwrap_cmd_shim(bin: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    let is_cmd = bin
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    if !cfg!(windows) || !is_cmd {
        return None;
    }
    let unwrapped = shim_target(bin);
    if let Err(why) = &unwrapped
        && !WARNED_SHIMS.locked().contains(&bin.to_path_buf())
    {
        WARNED_SHIMS.locked().push(bin.to_path_buf());
        let name = bin
            .file_name()
            .map_or_else(|| bin.to_string_lossy(), std::ffi::OsStr::to_string_lossy);
        log::warn!(
            shim:% = name, why:% = why;
            "{{shim}} runs through cmd.exe, whose command line is held to 8,191 characters: {{why}}"
        );
    }
    unwrapped.ok()
}

/// The program and script behind the `.cmd` shim at `bin`, or why there is none.
fn shim_target(bin: &Path) -> Result<(PathBuf, Option<PathBuf>), &'static str> {
    let text = std::fs::read_to_string(bin).map_err(|_e| "the shim cannot be read")?;
    let dir = bin.parent().ok_or("the shim has no folder")?;
    let target = cmd_shim_target(&text).ok_or("the shim names no script in its folder")?;
    let target = dir.join(target);
    if !target.is_file() {
        return Err("the script the shim names is missing");
    }
    if target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Ok((target, None));
    }
    let node = Some(dir.join("node.exe"))
        .filter(|p| p.is_file())
        .or_else(|| find_binary("node"))
        .ok_or("node is not found")?;
    Ok((node, Some(target)))
}

/// The script a `.cmd` shim runs, relative to its folder.
fn cmd_shim_target(text: &str) -> Option<&str> {
    text.split('"')
        .filter_map(|part| {
            part.strip_prefix("%dp0%\\")
                .or_else(|| part.strip_prefix("%~dp0\\"))
        })
        .rfind(|rest| !rest.eq_ignore_ascii_case("node.exe"))
}

#[must_use]
pub fn user_command(program: &str) -> Command {
    let bin = find_binary(program).unwrap_or_else(|| PathBuf::from(program));
    let mut cmd = program_command(&bin);
    for (key, value) in crate::platform::login_env().iter() {
        if key != "PATH" {
            cmd.env(key, value);
        }
    }
    let mut paths = Vec::new();
    if let Some(dir) = bin.parent().filter(|d| !d.as_os_str().is_empty()) {
        paths.push(dir.to_path_buf());
    }
    if let Some(search) = crate::platform::search_path() {
        for dir in std::env::split_paths(&search) {
            if !paths.contains(&dir) {
                paths.push(dir);
            }
        }
    }
    if !paths.is_empty()
        && let Ok(joined) = std::env::join_paths(paths)
    {
        cmd.env("PATH", joined);
    }
    cmd
}

#[must_use]
pub fn launch_command(program: &str) -> Command {
    let cwd = std::env::current_dir().unwrap_or_default();
    let caller_path = std::env::var_os("PATH");
    let bin = crate::platform::processes::programs::find_in(program, caller_path.clone(), &cwd)
        .or_else(|| find_binary(program))
        .unwrap_or_else(|| PathBuf::from(program));
    let mut cmd = program_command(&bin);
    let mut paths = Vec::new();
    if let Some(dir) = bin.parent().filter(|d| !d.as_os_str().is_empty()) {
        paths.push(dir.to_path_buf());
    }
    if let Some(caller) = caller_path {
        for dir in std::env::split_paths(&caller) {
            if !paths.contains(&dir) {
                paths.push(dir);
            }
        }
    }
    if let Some(search) = crate::platform::search_path() {
        for dir in std::env::split_paths(&search) {
            if !paths.contains(&dir) {
                paths.push(dir);
            }
        }
    }
    if !paths.is_empty()
        && let Ok(joined) = std::env::join_paths(paths)
    {
        cmd.env("PATH", joined);
    }
    cmd
}

/// Resolves the shell executable for `choice`, returning `None` when unknown.
#[must_use]
pub fn agent_shell_for_choice(choice: ShellChoice) -> Option<String> {
    use crate::platform::{command_shell, find_shell, is_posix, login_shell};
    if cfg!(windows) {
        return crate::platform::effective_shell();
    }
    match choice {
        ShellChoice::BashOrZsh => find_shell("bash").or_else(|| find_shell("zsh")),
        ShellChoice::LoginPosix => login_shell().filter(|shell| is_posix(shell)),
        ShellChoice::Command => command_shell(),
    }
}
