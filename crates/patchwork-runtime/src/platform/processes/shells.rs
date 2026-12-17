//! The login shells agents and the terminal run in.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::platform::{find_program, host_command, login_env, path_var, search_path};

/// Entries in /etc/shells that aren't shells to run agents in: git's push-only shell, and
/// systemd's placeholder for accounts without a shell.
const NOT_AGENT_SHELLS: [&str; 2] = ["git-shell", "systemd-home-fallback-shell"];

/// Shells from /etc/shells that are installed, for the shell choice in settings.
///
/// Entries that resolve to the same binary (such as /bin/zsh and /usr/bin/zsh) are listed once,
/// under the real path when /etc/shells has it. Windows has no such file, so its shells are looked
/// for.
pub fn available_shells() -> Vec<String> {
    if cfg!(windows) {
        return windows_shells();
    }
    let listed: Vec<(String, PathBuf)> = std::fs::read_to_string("/etc/shells")
        .unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('/') && Path::new(line).is_file())
        .filter(|line| {
            let name = Path::new(line).file_name().and_then(|n| n.to_str());
            !name.is_some_and(|n| NOT_AGENT_SHELLS.contains(&n))
        })
        .map(|line| {
            let real = std::fs::canonicalize(line).unwrap_or_else(|_| PathBuf::from(line));
            (line.to_string(), real)
        })
        .collect();
    listed
        .iter()
        .filter(|(path, real)| {
            let kept = listed
                .iter()
                .find(|(p, r)| r == real && Path::new(p) == real.as_path())
                .or_else(|| listed.iter().find(|(_, r)| r == real));
            kept.is_some_and(|(p, _)| p == path)
        })
        .map(|(path, _)| path.clone())
        .collect()
}

/// The login shell in the passwd database for the current user. Windows has none.
#[cfg(unix)]
pub fn login_shell() -> Option<String> {
    let user = nix::unistd::User::from_uid(nix::unistd::getuid()).ok()??;
    user.shell
        .to_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(not(unix))]
#[must_use]
pub fn login_shell() -> Option<String> {
    None
}

/// The shells installed on Windows, best for agents first: Git Bash, since models write commands
/// for a POSIX shell, then PowerShell and cmd.
fn windows_shells() -> Vec<String> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let find = |name: &str| crate::platform::processes::programs::find_in(name, path_var(), &cwd);
    let shells = [
        git_bash(),
        find("pwsh"),
        find("powershell"),
        std::env::var_os("ComSpec")
            .map(PathBuf::from)
            .or_else(|| find("cmd")),
    ];
    shells
        .into_iter()
        .flatten()
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

/// The user's shell: the login shell, otherwise the SHELL environment variable.
///
/// On Windows, which has no login shell, the best installed one comes before SHELL, which Git Bash
/// sets to a path only it can read. None when nothing is known.
#[must_use]
pub fn effective_shell() -> Option<String> {
    let windows_default = cfg!(windows)
        .then(|| available_shells().first().cloned())
        .flatten();
    login_shell()
        .or(windows_default)
        .or_else(|| std::env::var("SHELL").ok().filter(|s| !s.is_empty()))
}

/// Shells that read the POSIX command language, which models write their commands in.
const POSIX_SHELLS: [&str; 5] = ["sh", "bash", "zsh", "dash", "ksh"];

/// A shell's program name, such as `zsh` for `/usr/bin/zsh` or `pwsh` for `pwsh.exe`.
#[must_use]
pub fn shell_name(shell: &str) -> String {
    Path::new(shell)
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Whether `shell` reads POSIX commands, as fish and Nushell do not.
#[must_use]
pub fn is_posix(shell: &str) -> bool {
    POSIX_SHELLS.contains(&shell_name(shell).as_str())
}

/// The installed shell named `name`, from the PATH the user's shell sets up.
///
/// On Windows, `bash` is Git Bash. The `bash.exe` in System32, which the PATH finds first, starts
/// WSL, another system with its own files and programs; WSL is started only by its own name,
/// `wsl`.
#[must_use]
pub fn find_shell(name: &str) -> Option<String> {
    let path = Path::new(name);
    let bare_bash = path.components().count() == 1 && shell_name(name) == "bash";
    if cfg!(windows) && (bare_bash || starts_wsl(path)) {
        return git_bash().map(|path| path.to_string_lossy().into_owned());
    }
    find_program(name).map(|path| path.to_string_lossy().into_owned())
}

/// Whether `shell` is the `bash.exe` in Windows' system folder, which starts WSL.
#[must_use]
pub fn starts_wsl(shell: &Path) -> bool {
    let in_system = shell
        .parent()
        .and_then(Path::file_name)
        .and_then(|dir| dir.to_str())
        .is_some_and(|dir| {
            ["system32", "sysnative", "syswow64"].contains(&dir.to_ascii_lowercase().as_str())
        });
    cfg!(windows) && in_system && shell_name(&shell.to_string_lossy()) == "bash"
}

/// Git Bash, which Git for Windows installs.
///
/// It is looked for beside the `git` the PATH finds, where Git's installer records its folder, in
/// the folders it installs to by default, and, for a copy that installs `git` as a shim, such as
/// Scoop's, from the folder `git --exec-path` names.
#[must_use]
pub fn git_bash() -> Option<PathBuf> {
    // Asked once: a Git without bash, such as MinGit, would otherwise start `git` at every look.
    static ASKED: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    if !cfg!(windows) {
        return None;
    }
    // `<git>\cmd\git.exe`, `<git>\bin\git.exe` or `<git>\mingw64\bin\git.exe`, and
    // `<git>\mingw64\libexec\git-core`.
    let in_git = |found: &Path| {
        found
            .ancestors()
            .skip(1)
            .take(4)
            .map(|dir| dir.join(r"bin\bash.exe"))
            .find(|bash| bash.is_file())
    };
    let cwd = std::env::current_dir().unwrap_or_default();
    let on_path = crate::platform::processes::programs::find_in("git", path_var(), &cwd);
    if let Some(bash) = on_path.as_deref().and_then(in_git) {
        return Some(bash);
    }
    let installed = git_install_folders()
        .into_iter()
        .map(|dir| dir.join(r"bin\bash.exe"))
        .find(|bash| bash.is_file());
    if installed.is_some() {
        return installed;
    }
    let git = on_path?;
    ASKED
        .get_or_init(|| {
            let out = crate::platform::command(git)
                .arg("--exec-path")
                .output()
                .ok()?;
            let folder = String::from_utf8_lossy(&out.stdout).trim().to_string();
            // `<git>/mingw64/libexec/git-core`, whose ancestors `in_git` reads past its first.
            (out.status.success() && !folder.is_empty())
                .then(|| in_git(&Path::new(&folder).join("git")))
                .flatten()
        })
        .clone()
}

/// The folders Git for Windows is installed in: the one its installer records for the machine and
/// for the user, then its default ones.
#[cfg(windows)]
fn git_install_folders() -> Vec<PathBuf> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let recorded = [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .filter_map(|root| {
            RegKey::predef(root)
                .open_subkey(r"SOFTWARE\GitForWindows")
                .and_then(|key| key.get_value::<String, _>("InstallPath"))
                .ok()
                .map(PathBuf::from)
        });
    let defaults = [("ProgramFiles", ""), ("LOCALAPPDATA", "Programs")]
        .into_iter()
        .filter_map(|(var, under)| {
            Some(
                PathBuf::from(std::env::var_os(var)?)
                    .join(under)
                    .join("Git"),
            )
        });
    recorded.chain(defaults).collect()
}

#[cfg(not(windows))]
fn git_install_folders() -> Vec<PathBuf> {
    Vec::new()
}

/// The shell that runs commands a model, a hook or a check writes: bash, which they are written
/// for, else `sh`. On Windows, the user's shell, since agents there are told which one runs.
pub fn command_shell() -> Option<String> {
    if cfg!(windows) {
        return std::env::var("SHELL")
            .ok()
            .filter(|shell| Path::new(shell).is_file())
            .or_else(effective_shell);
    }
    find_shell("bash").or_else(|| Some("/bin/sh".into()))
}

/// A command that runs `command` in [`command_shell`] and exits.
///
/// The shell skips its startup files, which may print, prompt or start tmux, and runs in the
/// environment they set up instead ([`login_env`]), with the PATH a terminal has. Output stays
/// plain text, without colour or a pager waiting for keys. The caller picks the folder, pipes and
/// process group.
#[must_use]
pub fn shell_command(command: &str) -> Option<Command> {
    let shell = command_shell()?;
    let mut cmd = host_command(&shell);
    if shell_name(&shell) == "bash" {
        cmd.args(["--noprofile", "--norc"]);
    }
    cmd.args(shell_args(&shell, command))
        .envs(login_env().iter().map(|(k, v)| (k, v)))
        .env_remove("BASH_ENV")
        .env_remove("ENV")
        .envs([
            ("TERM", "dumb"),
            ("NO_COLOR", "1"),
            ("PAGER", "cat"),
            ("GIT_PAGER", "cat"),
        ]);
    if let Some(path) = search_path() {
        cmd.env("PATH", path);
    }
    Some(cmd)
}

/// The arguments that make `shell` run `command` and exit.
pub fn shell_args(shell: &str, command: &str) -> Vec<String> {
    match shell_name(shell).as_str() {
        "cmd" => vec!["/C".into(), command.into()],
        "powershell" | "pwsh" => ["-NoProfile", "-NonInteractive", "-Command", command]
            .map(String::from)
            .into(),
        _ => vec!["-c".into(), command.into()],
    }
}
