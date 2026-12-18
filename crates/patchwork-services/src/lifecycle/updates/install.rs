//! Puts a checked download in place of the running copy, as each system allows: the AppImage
//! file on Linux, the app bundle on macOS, and on Windows the release's MSI over a copy the MSI
//! installed or the exe over one that runs on its own. The running copy keeps going on the files
//! it opened, and the new one runs from the next start.

use std::path::{Path, PathBuf};

use super::channel::UpdateChannel;
use crate::platform::Error;

/// Whether this copy can replace itself: a release build that runs from an AppImage, a managed
/// standalone installation, an app bundle, a Windows MSI installation, or a Windows exe in a
/// folder the user can write to.
pub(super) fn can_install() -> bool {
    if cfg!(debug_assertions) {
        return false;
    }
    if cfg!(windows) {
        windows_target().is_some()
    } else if cfg!(target_os = "macos") {
        app_bundle().is_some()
    } else {
        linux_target().is_some()
    }
}

/// The extension of this system's file among a release's downloads.
pub(super) fn asset_kind() -> &'static str {
    if cfg!(windows) {
        if matches!(windows_target(), Some(WindowsTarget::Msi(_))) {
            "msi"
        } else {
            "exe"
        }
    } else if cfg!(target_os = "macos") {
        "dmg"
    } else {
        "AppImage"
    }
}

/// The file an update replaces and Patchwork restarts into, where that is not the running
/// executable as the system reports it.
pub(crate) fn restart_path() -> Option<PathBuf> {
    if cfg!(windows) {
        // An MSI update moves the running exe out of the install folder, so the installed one is
        // named outright.
        return match windows_target()? {
            WindowsTarget::Msi(exe) => Some(exe.clone()),
            WindowsTarget::Exe => None,
        };
    }
    if cfg!(target_os = "macos") {
        return None;
    }
    linux_target().map(|target| match target {
        LinuxTarget::AppImage(path) | LinuxTarget::Binary(path, _) => path.clone(),
    })
}

/// How a Windows copy is updated.
enum WindowsTarget {
    /// Patchwork's MSI installed this exe, so the next release's MSI replaces it, and Settings >
    /// Apps, repair and uninstall all know the version that runs.
    Msi(PathBuf),
    /// The exe runs on its own from a folder the user can write to, and the next release's exe
    /// replaces it.
    Exe,
}

/// How this copy is updated on Windows, read once, before an update moves the running exe. None
/// elsewhere, and for an exe on its own in a folder the user cannot write to, such as Program
/// Files, which only reports new versions.
fn windows_target() -> Option<&'static WindowsTarget> {
    static TARGET: std::sync::OnceLock<Option<WindowsTarget>> = std::sync::OnceLock::new();
    TARGET
        .get_or_init(|| {
            if !cfg!(windows) {
                return None;
            }
            let exe = std::env::current_exe().ok()?;
            if msi_installed(&exe) {
                return Some(WindowsTarget::Msi(exe));
            }
            writable(exe.parent()?).then_some(WindowsTarget::Exe)
        })
        .as_ref()
}

/// Whether Patchwork's MSI installed `exe`: it is in the folder the MSI records in
/// `HKCU\Software\Patchwork`. The record is part of the exe's component, so uninstalling removes
/// it with the exe.
#[cfg(windows)]
fn msi_installed(exe: &Path) -> bool {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;
    let Ok(folder) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Patchwork")
        .and_then(|key| key.get_value::<String, _>("InstallFolder"))
    else {
        return false;
    };
    let installed = Path::new(&folder).canonicalize();
    let running = exe.canonicalize();
    matches!(
        (installed, running),
        (Ok(installed), Ok(running)) if running.parent() == Some(installed.as_path())
    )
}

#[cfg(not(windows))]
fn msi_installed(_exe: &Path) -> bool {
    false
}

/// Whether the user can make files in `folder`, found by making one and removing it.
fn writable(folder: &Path) -> bool {
    let probe = folder.join(format!(".patchwork-update-{}", std::process::id()));
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .is_ok();
    if made {
        let _ = std::fs::remove_file(&probe);
    }
    made
}

enum LinuxTarget {
    AppImage(PathBuf),
    Binary(PathBuf, UpdateChannel),
}

#[derive(serde::Deserialize)]
struct Receipt {
    schema_version: u32,
    managed_by: String,
    install_type: String,
    architecture: String,
    channel: UpdateChannel,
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

/// The channel a managed standalone install was set up for, from its receipt.
pub(super) fn channel() -> Option<UpdateChannel> {
    match linux_target()? {
        LinuxTarget::Binary(_, channel) => Some(*channel),
        LinuxTarget::AppImage(_) => None,
    }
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

/// Where an MSI update moves the running exe: out of the install folder, so the installer finds
/// none of its files in use, and on the same drive, so the move is a rename.
#[cfg(windows)]
fn moved_aside() -> PathBuf {
    crate::platform::dirs()
        .cache
        .join("updates")
        .join("previous.exe")
}

/// Removes the exe the last update replaced or moved aside.
#[cfg(windows)]
pub(super) fn sweep() {
    // Read before an update can move the running exe.
    let _ = windows_target();
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(replaced(&exe));
    }
    let _ = std::fs::remove_file(moved_aside());
}

/// Installs the checked download the way this copy was installed.
#[cfg(windows)]
pub(super) fn install(file: &Path) -> Result<(), Error> {
    let result = match windows_target() {
        Some(WindowsTarget::Msi(exe)) => install_msi(file, exe),
        Some(WindowsTarget::Exe) => replace_exe(file),
        None => Err("This copy of Patchwork can't replace itself.".into()),
    };
    let _ = std::fs::remove_file(file);
    result
}

/// Renames the running exe aside and puts the checked one in its place.
#[cfg(windows)]
fn replace_exe(file: &Path) -> Result<(), Error> {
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
    result.map_err(Error::from)
}

/// Runs the release's MSI over the installed one, without a window. Its major upgrade removes
/// the installed version and installs the new one in its place.
///
/// The running exe is moved out of the install folder first. Windows lets a running exe be
/// renamed but not replaced, and the installer would otherwise find it in use and close
/// Patchwork or leave the new exe for after a reboot. It is put back when the install fails.
#[cfg(windows)]
fn install_msi(msi: &Path, exe: &Path) -> Result<(), Error> {
    let aside = moved_aside();
    let _ = std::fs::remove_file(&aside);
    std::fs::rename(exe, &aside)
        .map_err(|e| format!("Could not replace {}: {e}", exe.display()))?;
    let log = msi.with_extension("log");
    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let ran = crate::platform::command(system.join(r"System32\msiexec.exe"))
        .arg("/i")
        .arg(msi)
        // Without Restart Manager, a file still in use waits for a reboot rather than having the
        // installer close whatever holds it, which could be Patchwork.
        .args([
            "/qn",
            "/norestart",
            "MSIRESTARTMANAGERCONTROL=Disable",
            "/l*v",
        ])
        .arg(&log)
        .stdin(std::process::Stdio::null())
        .status();
    // 3010: installed, and Windows asks for a restart it does not need for Patchwork.
    let result = match ran {
        Ok(status) if matches!(status.code(), Some(0 | 3010)) => {
            let _ = std::fs::remove_file(&log);
            Ok(())
        }
        Ok(status) => Err(format!(
            "The installer stopped with code {}. Its log is {}",
            status.code().unwrap_or(-1),
            log.display()
        )),
        Err(e) => Err(format!("Could not start the installer: {e}")),
    };
    if result.is_err() && !exe.exists() {
        let _ = std::fs::rename(&aside, exe);
    }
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
    let done = crate::platform::command(program)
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
        Some(LinuxTarget::Binary(_, UpdateChannel::Nightly))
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
