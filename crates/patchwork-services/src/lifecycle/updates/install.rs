//! Puts a checked download in place of the running copy, as each system allows: the AppImage
//! file on Linux, the exe on Windows, the app bundle on macOS. The running copy keeps going on
//! the files it opened, and the new one runs from the next start.

use std::path::{Path, PathBuf};

use crate::platform::Error;

/// Whether this copy can replace itself: a release build that runs from an AppImage, a managed
/// standalone installation, an app bundle, or the Windows exe.
pub(super) fn can_install() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    if cfg!(windows) {
        true
    } else if cfg!(target_os = "macos") {
        app_bundle().is_some()
    } else {
        linux_target().is_some()
    }
}

/// The file an update replaces and Patchwork restarts into, where that is not the running
/// executable as the system reports it.
pub(crate) fn restart_path() -> Option<PathBuf> {
    if cfg!(any(windows, target_os = "macos")) {
        return None;
    }
    linux_target().map(|target| match target {
        LinuxTarget::AppImage(path) | LinuxTarget::Binary(path, _) => path.clone(),
    })
}

enum LinuxTarget {
    AppImage(PathBuf),
    Binary(PathBuf, Channel),
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Channel {
    Stable,
    Nightly,
}

#[derive(serde::Deserialize)]
struct Receipt {
    schema_version: u32,
    managed_by: String,
    install_type: String,
    architecture: String,
    channel: Channel,
}

fn managed_target(root: &Path, exe: &Path) -> Option<LinuxTarget> {
    let launcher = root.join("current/launcher");
    let receipt: Receipt =
        serde_json::from_slice(&std::fs::read(root.join("install.json")).ok()?).ok()?;
    if receipt.schema_version != 1
        || receipt.managed_by != "patchwork"
        || receipt.install_type != "standalone"
        || receipt.architecture != std::env::consts::ARCH
        || exe != root.join("current/bin/patchwork").canonicalize().ok()?
        || exe.parent()?.parent()?.parent()? != root.join("versions").canonicalize().ok()?
        || !launcher.is_file()
    {
        return None;
    }
    Some(LinuxTarget::Binary(launcher, receipt.channel))
}

fn linux_target() -> Option<&'static LinuxTarget> {
    static TARGET: std::sync::OnceLock<Option<LinuxTarget>> = std::sync::OnceLock::new();
    TARGET
        .get_or_init(|| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            if let Some(image) = std::env::var_os("APPIMAGE") {
                return Some(LinuxTarget::AppImage(image.into()));
            }
            let root = dirs::home_dir()?.join(".local/lib/patchwork");
            managed_target(&root, &std::env::current_exe().ok()?)
        })
        .as_ref()
}

pub(super) fn standalone() -> Option<&'static Path> {
    match linux_target()? {
        LinuxTarget::Binary(path, _) => Some(path),
        LinuxTarget::AppImage(_) => None,
    }
}

pub(super) fn nightly() -> bool {
    matches!(
        linux_target(),
        Some(LinuxTarget::Binary(_, Channel::Nightly))
    )
}

/// Confirm startup only from the active standalone executable.
pub fn confirm_startup() {
    if let Some(root) = standalone().and_then(|path| path.parent()?.parent()) {
        let pending = root.join("pending");
        if std::fs::read_to_string(&pending).is_ok_and(|v| v.trim() == crate::platform::VERSION) {
            let _ = std::fs::remove_file(pending);
        }
    }
}

/// The `.app` bundle this copy runs from, on macOS.
fn app_bundle() -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    // Patchwork.app/Contents/MacOS/patchwork
    let bundle = exe.parent()?.parent()?.parent()?;
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

/// Standalone archives are handled by the managed launcher.
#[cfg(all(unix, not(target_os = "macos")))]
pub(super) fn install(file: &Path) -> Result<(), Error> {
    let result = match linux_target() {
        Some(LinuxTarget::AppImage(target)) => replace(file, target),
        _ => Err("This copy of Patchwork can't replace itself.".into()),
    };
    let _ = std::fs::remove_file(file);
    result
}

/// Copies `file` beside `target` and moves it into place, so the move is a rename on one
/// filesystem and `target` is never half written.
#[cfg(all(unix, not(target_os = "macos")))]
fn replace(file: &Path, target: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    let staged = target.with_extension("download");
    let result = std::fs::copy(file, &staged)
        .and_then(|_| std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)))
        .and_then(|()| std::fs::rename(&staged, target))
        .map_err(|e| format!("Could not replace {}: {e}", target.display()));
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result.map_err(Error::from)
}

/// Where the exe an update replaced waits to be removed: Windows lets a running exe be renamed,
/// not deleted.
#[cfg(windows)]
fn replaced(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

/// Removes the exe the last update replaced.
#[cfg(windows)]
pub(super) fn sweep() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(replaced(&exe));
    }
}

/// Renames the running exe aside and puts the checked one in its place.
#[cfg(windows)]
pub(super) fn install(file: &Path) -> Result<(), Error> {
    let exe = std::env::current_exe().map_err(|e| format!("Failed to find Patchwork: {e}"))?;
    let old = replaced(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| format!("Could not replace {}: {e}", exe.display()))?;
    let result = std::fs::copy(file, &exe)
        .map(|_| ())
        .map_err(|e| format!("Could not replace {}: {e}", exe.display()));
    if result.is_err() {
        let _ = std::fs::rename(&old, &exe);
    }
    let _ = std::fs::remove_file(file);
    result.map_err(Error::from)
}

/// Swaps the app bundle for the one in the checked disk image.
#[cfg(target_os = "macos")]
pub(super) fn install(file: &Path) -> Result<(), Error> {
    let result = install_bundle(file);
    let _ = std::fs::remove_file(file);
    result
}

/// Runs `program` and waits for it; an error names `doing`.
#[cfg(target_os = "macos")]
fn run(program: &str, args: &[&std::ffi::OsStr], doing: &str) -> Result<(), Error> {
    let done = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Could not {doing}: {e}"))?;
    if done.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&done.stderr);
    Err(format!("Could not {doing}: {}", said.trim()).into())
}

/// Copies the new bundle out of the disk image to beside the running one, then swaps them. A
/// bundle in a folder the user cannot write to is not replaced.
#[cfg(target_os = "macos")]
fn install_bundle(image: &Path) -> Result<(), Error> {
    let bundle = app_bundle().ok_or("Not running from an app bundle.")?;
    let parent = bundle.parent().ok_or("The app bundle has no folder.")?;
    let staging = parent.join(".patchwork-update");
    let _ = std::fs::remove_dir_all(&staging);
    let mount = staging.join("image");
    std::fs::create_dir_all(&mount).map_err(|e| {
        format!(
            "Patchwork cannot write to {}, so download the update from the releases page: {e}",
            parent.display()
        )
    })?;
    let result = (|| {
        let new = staging.join("Patchwork.app");
        run(
            "hdiutil",
            &[
                "attach".as_ref(),
                "-nobrowse".as_ref(),
                "-readonly".as_ref(),
                "-noautoopen".as_ref(),
                "-mountpoint".as_ref(),
                mount.as_os_str(),
                image.as_os_str(),
            ],
            "open the update",
        )?;
        let copied = run(
            "ditto",
            &[mount.join("Patchwork.app").as_os_str(), new.as_os_str()],
            "unpack the update",
        );
        let _ = run(
            "hdiutil",
            &["detach".as_ref(), mount.as_os_str(), "-force".as_ref()],
            "close the update",
        );
        copied?;
        let old = staging.join("previous.app");
        std::fs::rename(&bundle, &old)
            .map_err(|e| format!("Could not replace {}: {e}", bundle.display()))?;
        if let Err(e) = std::fs::rename(&new, &bundle) {
            let _ = std::fs::rename(&old, &bundle);
            return Err(format!("Could not replace {}: {e}", bundle.display()).into());
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
#[test]
fn only_active_receipted_binary_is_managed() -> std::io::Result<()> {
    use std::fs;
    let root = std::env::temp_dir().join(format!("patchwork-update-{}", std::process::id()));
    fs::create_dir(&root)?;
    let active = root.join("versions/1.0.0");
    fs::create_dir_all(active.join("bin"))?;
    fs::write(active.join("launcher"), "")?;
    fs::write(active.join("bin/patchwork"), "")?;
    std::os::unix::fs::symlink(&active, root.join("current"))?;
    let exe = active.join("bin/patchwork").canonicalize()?;
    assert!(managed_target(&root, &exe).is_none());
    let receipt = r#"{"schema_version":1,"managed_by":"patchwork","install_type":"standalone","architecture":"x86_64","channel":"nightly"}"#;
    fs::write(root.join("install.json"), receipt)?;
    assert!(matches!(
        managed_target(&root, &exe),
        Some(LinuxTarget::Binary(_, Channel::Nightly))
    ));
    fs::hard_link(&exe, root.join("other"))?;
    assert!(managed_target(&root, &root.join("other")).is_none());
    fs::write(
        root.join("install.json"),
        receipt.replace("patchwork", "external"),
    )?;
    assert!(managed_target(&root, &exe).is_none());
    fs::remove_dir_all(root)
}
