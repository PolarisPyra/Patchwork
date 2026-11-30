//! Programs on the user's system: the command and environment they run with.

// Rust guideline compliant 2026-10-09

#[cfg(windows)]
use std::path::PathBuf;

/// What to say when `what` could not be reached. A connection Windows refused to open at all
/// (error 10013) was stopped by a firewall or an antivirus, which only the person can change.
pub fn unreachable(what: &str, error: &dyn std::fmt::Display) -> String {
    let said = format!("Could not reach {what}: {error}");
    if blocked(&said) {
        format!(
            "{said}\n\nWindows Firewall or an antivirus is blocking Patchwork's connections. \
             Allow patchwork.exe in it, then try again."
        )
    } else {
        said
    }
}

/// Whether `error` says a firewall or an antivirus refused the connection, which trying again
/// does not change.
#[must_use]
pub fn blocked(error: &str) -> bool {
    error.contains("os error 10013")
}

/// The lines a program writes, with bytes that are not UTF-8 replaced. `BufRead::lines` ends at
/// the first such line, and a pipe nobody reads then fills and blocks the program writing to it.
pub fn lossy_lines(reader: impl std::io::BufRead) -> impl Iterator<Item = String> {
    reader.split(b'\n').map_while(Result::ok).map(|line| {
        String::from_utf8_lossy(&line)
            .trim_end_matches('\r')
            .to_string()
    })
}

/// Locking a mutex that a panicked thread may have left poisoned.
pub trait Locked<T: ?Sized> {
    /// Locks the mutex and keeps the data a panicked holder left behind.
    ///
    /// Everything Patchwork keeps behind a mutex stays usable after a panic, so the poison is
    /// ignored rather than spread to every later caller.
    fn locked(&self) -> std::sync::MutexGuard<'_, T>;
}

impl<T: ?Sized> Locked<T> for std::sync::Mutex<T> {
    fn locked(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// A command for a program on the user's system.
///
/// The AppImage's launcher points the library, Python, GTK and data paths into the AppImage for
/// Patchwork itself; agents, git, and the other programs Patchwork starts get the user's own paths
/// back. A copy restarted into an update inherits the previous copy's paths too, so entries in any
/// AppImage mount (`/tmp/.mount_*`) are removed, not only the ones in `APPDIR`.
pub fn host_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    hide_console(&mut cmd);
    for (key, value) in host_env_changes() {
        match value {
            Some(value) => cmd.env(key, value),
            None => cmd.env_remove(key),
        };
    }
    #[cfg(windows)]
    if let Some(path) = path_var() {
        cmd.env("PATH", path);
    }
    cmd
}

/// The PATH to find programs on.
///
/// On Windows that is the PATH as the system now has it, read from the registry ahead of the one
/// Patchwork started with: installers write the registry, and a running app never sees it change,
/// so a CLI installed after Patchwork opened would not be found until it restarted. Read at most
/// every few seconds.
#[must_use]
pub fn path_var() -> Option<std::ffi::OsString> {
    #[cfg(windows)]
    {
        use std::sync::Mutex;
        use std::time::{Duration, Instant};
        static CACHE: Mutex<Option<(Instant, Option<std::ffi::OsString>)>> = Mutex::new(None);
        let mut cache = CACHE.locked();
        if let Some((at, path)) = cache.as_ref()
            // Long enough to serve a burst of calls, short enough to see a newly installed program.
            && at.elapsed() < Duration::from_secs(3)
        {
            return path.clone();
        }
        let path = windows_path();
        *cache = Some((Instant::now(), path.clone()));
        path
    }
    #[cfg(not(windows))]
    std::env::var_os("PATH")
}

/// Starts a Windows console program with a hidden console of its own.
///
/// Starts a console program on Windows with a console of its own that has no window. Patchwork
/// has no console, so without this every program it starts, and every program an agent starts
/// in turn, opens a console window. Their children share the hidden console.
pub fn hide_console(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// The system's PATH, then the user's, from the registry, then the one Patchwork started with.
/// The `%NAME%` references in them are read from the registry too, so a variable an installer
/// added after Patchwork started, such as nvm's `NVM_HOME`, still resolves.
#[cfg(windows)]
fn windows_path() -> Option<std::ffi::OsString> {
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let keys = [
        RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
            .ok(),
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey("Environment")
            .ok(),
    ];
    let process_var = |name: &str| std::env::var(name).ok();
    // The user's variables win over the system's, as they do at sign-in. Variables Windows sets
    // per session, such as APPDATA, are only in Patchwork's own environment.
    let var = |name: &str| {
        keys.iter()
            .rev()
            .flatten()
            .find_map(|key| key.get_value::<String, _>(name).ok())
            .map(|value| expand_windows_vars(&value, &process_var))
            .or_else(|| process_var(name))
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for value in keys
        .iter()
        .flatten()
        .filter_map(|key| key.get_value::<String, _>("Path").ok())
    {
        paths.extend(std::env::split_paths(&expand_windows_vars(&value, &var)));
    }
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|p| !p.as_os_str().is_empty() && seen.insert(p.to_string_lossy().to_lowercase()));
    std::env::join_paths(paths).ok()
}

/// `%NAME%` references in a registry value, replaced with the values `var` gives them.
#[cfg(windows)]
pub fn expand_windows_vars(value: &str, var: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('%') {
            let name = &after[..end];
            match var(name) {
                Some(v) if !name.is_empty() => out.push_str(&v),
                _ => out.push_str(&rest[start..start + end + 2]),
            }
            rest = &after[end + 1..];
        } else {
            out.push_str(&rest[start..]);
            rest = "";
        }
    }
    out.push_str(rest);
    out
}

/// Patchwork's environment as `host_command` passes it on, without the AppImage's paths.
#[must_use]
pub fn host_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let changes: std::collections::HashMap<_, _> = host_env_changes().into_iter().collect();
    std::env::vars_os()
        .filter_map(|(key, value)| match changes.get(&key) {
            Some(Some(replaced)) => Some((key, replaced.into())),
            Some(None) => None,
            None => Some((key, value)),
        })
        .collect()
}

/// The variables `host_command` changes: each with its value without AppImage entries, or None
/// to remove it.
fn host_env_changes() -> Vec<(std::ffi::OsString, Option<String>)> {
    let appdir = std::env::var("APPDIR").ok().filter(|dir| !dir.is_empty());
    let in_appimage = |entry: &str| {
        appdir.as_deref().is_some_and(|dir| entry.starts_with(dir))
            || entry.split('/').any(|part| part.starts_with(".mount_"))
    };
    let mut changes = Vec::new();
    for (key, value) in std::env::vars_os() {
        let value = value.to_string_lossy();
        if !value.split(':').any(in_appimage) {
            continue;
        }
        let kept: Vec<&str> = value
            .split(':')
            .filter(|entry| !entry.is_empty() && !in_appimage(entry))
            .collect();
        changes.push((key, (!kept.is_empty()).then(|| kept.join(":"))));
    }
    for key in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        changes.push((key.into(), None));
    }
    changes.extend(
        claude_session_vars(std::env::vars_os().map(|(key, _)| key.to_string_lossy().into_owned()))
            .into_iter()
            .map(|key| (key.into(), None)),
    );
    changes
}

/// The variables a Claude Code session sets for the programs it starts, when Patchwork was itself
/// started from one. Inherited, they make an agent's `claude` act as part of that session (its
/// compact window, effort and session id) or refuse to start as a nested session, and a terminal
/// opened in Patchwork the same. The person's own choices stay: `CLAUDE_CODE_USE_*` (which provider),
/// `CLAUDE_CODE_OAUTH_TOKEN`, `CLAUDE_CONFIG_DIR` and `ANTHROPIC_*`.
fn claude_session_vars(keys: impl Iterator<Item = String>) -> Vec<String> {
    let keys: Vec<String> = keys.collect();
    if !keys.iter().any(|key| key == "CLAUDECODE") {
        return Vec::new();
    }
    keys.into_iter()
        .filter(|key| {
            matches!(key.as_str(), "CLAUDECODE" | "CLAUDE_PID" | "CLAUDE_EFFORT")
                || key.starts_with("CLAUDE_AGENT_SDK_")
                || (key.starts_with("CLAUDE_CODE_")
                    && !key.starts_with("CLAUDE_CODE_USE_")
                    && key != "CLAUDE_CODE_OAUTH_TOKEN")
        })
        .collect()
}

/// The program `name`, found the way a shell finds it.
///
/// A bare name is looked for in each folder of `path` in turn; a name with a folder in it is
/// taken from `cwd`. On Unix the file must be executable; on Windows a name without an extension
/// is tried with each of `PATHEXT`'s.
pub(crate) fn find_in(
    name: impl AsRef<std::ffi::OsStr>,
    path: Option<std::ffi::OsString>,
    cwd: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let name = std::path::Path::new(name.as_ref());
    if name.as_os_str().is_empty() {
        return None;
    }
    if name.is_absolute() || name.components().count() > 1 {
        return runnable(&cwd.join(name));
    }
    std::env::split_paths(&path?)
        .filter(|dir| !dir.as_os_str().is_empty())
        .find_map(|dir| runnable(&cwd.join(dir).join(name)))
}

/// `path` if it is a file Unix may run.
#[cfg(not(windows))]
fn runnable(path: &std::path::Path) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then(|| path.to_path_buf())
}

/// `path` if it is a file, else the first of it with an extension of `PATHEXT` added that is.
#[cfg(windows)]
fn runnable(path: &std::path::Path) -> Option<std::path::PathBuf> {
    /// What Windows runs when `PATHEXT` is unset.
    const DEFAULT_EXTENSIONS: &str = ".COM;.EXE;.BAT;.CMD";
    if path.extension().is_some() && path.is_file() {
        return Some(path.to_path_buf());
    }
    let extensions = std::env::var("PATHEXT").unwrap_or_else(|_| DEFAULT_EXTENSIONS.to_owned());
    extensions
        .split(';')
        .filter(|extension| !extension.is_empty())
        .map(|extension| {
            let mut file = path.as_os_str().to_owned();
            file.push(extension);
            std::path::PathBuf::from(file)
        })
        .find(|file| file.is_file())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::find_in;

    /// A folder of its own for one test, removed when it ends.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("patchwork-find-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("a folder");
            Self(dir)
        }

        /// Writes `name` under the folder with `mode`, and returns its path.
        fn file(&self, name: &str, mode: u32) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
            std::fs::write(&path, "#!/bin/sh\n").expect("a file");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("a mode");
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A PATH of `dirs`.
    fn path(dirs: &[&Path]) -> Option<std::ffi::OsString> {
        std::env::join_paths(dirs).ok()
    }

    #[test]
    fn the_first_executable_on_path_wins() {
        let folder = Folder::new();
        let first = folder.0.join("first");
        let second = folder.0.join("second");
        folder.file("first/tool", 0o644);
        let tool = folder.file("second/tool", 0o755);
        folder.file("third/tool", 0o755);
        let found = find_in(
            "tool",
            path(&[&first, &second, &folder.0.join("third")]),
            &folder.0,
        );
        assert_eq!(found, Some(tool));
        assert_eq!(find_in("tool", path(&[&first]), &folder.0), None);
    }

    #[test]
    fn a_folder_is_not_a_program() {
        let folder = Folder::new();
        std::fs::create_dir_all(folder.0.join("bin/tool")).expect("a folder");
        assert_eq!(
            find_in("tool", path(&[&folder.0.join("bin")]), &folder.0),
            None
        );
    }

    #[test]
    fn relative_names_and_folders_are_taken_from_cwd() {
        let folder = Folder::new();
        let tool = folder.file("bin/tool", 0o755);
        assert_eq!(
            find_in("bin/tool", None, &folder.0),
            Some(folder.0.join("bin/tool"))
        );
        assert_eq!(find_in(&tool, None, Path::new("/")), Some(tool.clone()));
        assert_eq!(
            find_in("tool", path(&[Path::new("bin")]), &folder.0),
            Some(folder.0.join("bin/tool"))
        );
    }

    #[test]
    fn nothing_is_found_without_a_path_or_a_name() {
        let folder = Folder::new();
        folder.file("tool", 0o755);
        assert_eq!(find_in("tool", None, &folder.0), None);
        assert_eq!(find_in("", path(&[&folder.0]), &folder.0), None);
        assert_eq!(find_in("tool", path(&[Path::new("")]), &folder.0), None);
    }
}
