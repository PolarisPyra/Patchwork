//! Signals to process groups and the user's editor. All functions are blocking.

// Rust guideline compliant 2026-10-09

use crate::platform::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(target_os = "linux")]
use crate::platform::new_id;

/// Opens the file `rel` of the project at `root` in an editor.
///
/// # Errors
///
/// Returns an error when none of the known editors or the system opener can be started.
pub fn open_in_editor(root: &str, rel: &str, token: Option<&str>) -> Result<(), Error> {
    if crate::platform::ssh::is_remote(root) {
        return Err("Files of a project on an SSH host open in Patchwork only".into());
    }
    let path = Path::new(root).join(rel);
    for program in EDITORS {
        let Some(mut cmd) = editor_command(program) else {
            continue;
        };
        if launch(&mut cmd, token, &path) {
            #[cfg(target_os = "linux")]
            raise_editor(program, &path);
            return Ok(());
        }
    }
    if launch(&mut system_opener(&path), token, &path) {
        #[cfg(target_os = "linux")]
        raise_editor("xdg-open", &path);
        return Ok(());
    }
    Err(format!(
        "No editor found (tried {} and the system opener)",
        EDITORS.join(", ")
    )
    .into())
}

const EDITORS: [&str; 5] = ["code", "code-insiders", "cursor", "zed", "idea"];

fn launch(cmd: &mut Command, token: Option<&str>, path: &Path) -> bool {
    pass_token(cmd, token);
    let spawned = cmd
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match spawned {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

/// The command that starts the editor `program`. An app started from the macOS Finder or the
/// Windows shell often has no editor launcher on its PATH, so the editors' app bundles and install
/// folders are looked for too.
fn editor_command(program: &str) -> Option<Command> {
    if let Some(found) = crate::platform::find_program(program) {
        return Some(crate::platform::host_command(found));
    }
    if cfg!(target_os = "macos") {
        let bundle = mac_bundle(program)?;
        let mut cmd = crate::platform::host_command("open");
        cmd.arg("-a").arg(bundle);
        return Some(cmd);
    }
    if cfg!(windows) {
        return windows_install(program).map(crate::platform::host_command);
    }
    Some(crate::platform::host_command(program))
}

fn mac_bundle(program: &str) -> Option<PathBuf> {
    let names: &[&str] = match program {
        "code" => &["Visual Studio Code.app"],
        "code-insiders" => &["Visual Studio Code - Insiders.app"],
        "cursor" => &["Cursor.app"],
        "zed" => &["Zed.app"],
        "idea" => &["IntelliJ IDEA.app", "IntelliJ IDEA CE.app"],
        _ => return None,
    };
    let user = std::env::var_os("HOME").map(|home| Path::new(&home).join("Applications"));
    [Some(PathBuf::from("/Applications")), user]
        .into_iter()
        .flatten()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|bundle| bundle.is_dir())
}

fn windows_install(program: &str) -> Option<PathBuf> {
    let folder = match program {
        "code" => r"Microsoft VS Code\bin\code.cmd",
        "code-insiders" => r"Microsoft VS Code Insiders\bin\code-insiders.cmd",
        "cursor" => r"cursor\resources\app\bin\cursor.cmd",
        "zed" => r"Zed\bin\zed.exe",
        _ => return None,
    };
    let local = std::env::var_os("LOCALAPPDATA").map(|d| Path::new(&d).join("Programs"));
    let system = std::env::var_os("ProgramFiles").map(PathBuf::from);
    [local, system]
        .into_iter()
        .flatten()
        .map(|dir| dir.join(folder))
        .find(|p| p.is_file())
}

/// What opens `path` when no known editor is installed: the default text editor for a file, and
/// the file manager for a folder.
fn system_opener(path: &Path) -> Command {
    let file = path.is_file();
    if cfg!(target_os = "macos") {
        let mut cmd = crate::platform::host_command("open");
        if file {
            cmd.arg("-t");
        }
        cmd
    } else if cfg!(windows) {
        crate::platform::host_command(if file { "notepad" } else { "explorer" })
    } else {
        crate::platform::host_command("xdg-open")
    }
}

/// On KDE, brings the editor's window to the front once it shows the file. KWin's focus-stealing
/// prevention keeps a window behind when the app that raises it has no activation token, and a
/// running editor that is handed the file never gets one. A KWin script may activate any
/// window, so one watches for the editor window whose title names the file, for a few seconds.
#[cfg(target_os = "linux")]
fn raise_editor(program: &str, path: &Path) {
    let on_kde = std::env::var("XDG_CURRENT_DESKTOP")
        .is_ok_and(|desktop| desktop.split(':').any(|d| d == "KDE"));
    if !on_kde {
        return;
    }
    let Some(file) = path.file_name().map(|f| f.to_string_lossy().into_owned()) else {
        return;
    };
    // `xdg-open` picks the app, so any window but Patchwork's own may be the editor.
    let app = if program == "xdg-open" {
        String::new()
    } else {
        program.to_lowercase()
    };
    let script = format!(
        r"const file = {file}, app = {app}, own = {own};
let done = false;
function raise(w) {{
  if (done || !w.normalWindow || w.pid === own || !w.caption.includes(file)) return;
  const names = [w.resourceName, w.resourceClass, w.desktopFileName].map((n) => String(n).toLowerCase());
  if (app && !names.some((n) => n.includes(app))) return;
  done = true;
  w.minimized = false;
  workspace.activeWindow = w;
}}
function watch(w) {{
  raise(w);
  w.captionChanged.connect(() => raise(w));
}}
workspace.windowList().forEach(watch);
workspace.windowAdded.connect(watch);
",
        file = serde_json::to_string(&file).unwrap_or_default(),
        app = serde_json::to_string(&app).unwrap_or_default(),
        own = std::process::id(),
    );
    let name = format!("patchwork-raise-{}", new_id());
    let script_path = std::env::temp_dir().join(format!("{name}.js"));
    if std::fs::write(&script_path, script).is_err() {
        return;
    }
    let kwin = |method: &str, args: &[&str]| {
        crate::platform::host_command("gdbus")
            .args([
                "call",
                "--session",
                "-d",
                "org.kde.KWin",
                "-o",
                "/Scripting",
                "-m",
            ])
            .arg(format!("org.kde.kwin.Scripting.{method}"))
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    std::thread::spawn(move || {
        let script = script_path.to_string_lossy();
        if kwin("loadScript", &[&script, &name]) && kwin("start", &[]) {
            // Long enough for a cold editor to start; the script stops watching when unloaded.
            std::thread::sleep(std::time::Duration::from_secs(8));
            kwin("unloadScript", &[&name]);
        }
        let _ = std::fs::remove_file(&script_path);
    });
}

/// Passes `token` to a program the app starts. On Wayland a window a program opens is only
/// raised if the request carries an activation token from the compositor, which the desktop reads
/// from `XDG_ACTIVATION_TOKEN`.
fn pass_token(cmd: &mut Command, token: Option<&str>) {
    if let Some(token) = token {
        cmd.env("XDG_ACTIVATION_TOKEN", token);
    }
}
