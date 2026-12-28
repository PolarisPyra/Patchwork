//! Opening files, folders, and URLs with the system's default handler.
//!
//! On Windows, GPUI initializes COM with `CoIncrementMTAUsage`, placing uninitialized threadpool
//! threads in the implicit MTA. Calling `ShellExecuteW` or `SHOpenFolderAndSelectItems` from an
//! MTA thread can fail or crash shell extensions that require a single-threaded apartment. Each
//! Windows shell call therefore runs on a dedicated OS thread with an STA COM apartment and
//! normalizes paths (stripping `\\?\` verbatim prefixes and converting `/` to `\`).

use std::path::Path;

/// Opens `path` with the system's default application without blocking the caller.
pub fn open_path(path: &Path) {
    let path = path.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("patchwork-shell-open".to_owned())
        .spawn(move || {
            #[cfg(windows)]
            let result = win32::in_sta(|| win32::open_path(&path));
            #[cfg(not(windows))]
            let result = open_path_blocking(&path);
            if let Err(error) = result {
                log::warn!(
                    path:% = path.display(),
                    error:% = error;
                    "couldn't open path with system handler: {{error}}"
                );
            }
        });
}

/// Reveals `path` in the system's file manager without blocking the caller.
pub fn reveal_path(path: &Path) {
    let path = path.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("patchwork-shell-reveal".to_owned())
        .spawn(move || {
            #[cfg(windows)]
            let result = win32::in_sta(|| win32::reveal_path(&path));
            #[cfg(not(windows))]
            let result = reveal_path_blocking(&path);
            if let Err(error) = result {
                log::warn!(
                    path:% = path.display(),
                    error:% = error;
                    "couldn't reveal path in file manager: {{error}}"
                );
            }
        });
}

/// Opens `url` in the system's default browser or handler without blocking the caller.
pub fn open_url(url: &str) {
    if url.is_empty() {
        return;
    }
    let url = url.to_owned();
    let _ = std::thread::Builder::new()
        .name("patchwork-shell-url".to_owned())
        .spawn(move || {
            #[cfg(windows)]
            let result = win32::in_sta(|| win32::open_url(&url));
            #[cfg(not(windows))]
            let result = open_url_blocking(&url);
            if let Err(error) = result {
                log::warn!(
                    url = url.as_str(),
                    error:% = error;
                    "couldn't open URL with system handler: {{error}}"
                );
            }
        });
}

/// Opens `path` with the system's default application and reports launch errors.
pub fn open_path_blocking(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        win32::run_on_sta("patchwork-shell-open-sta", {
            let path = path.to_path_buf();
            move || win32::open_path(&path)
        })
    }
    #[cfg(not(windows))]
    {
        let mut cmd = if cfg!(target_os = "macos") {
            crate::platform::host_command("open")
        } else {
            crate::platform::host_command("xdg-open")
        };
        cmd.arg(path);
        spawn_detached(cmd)
    }
}

/// Reveals `path` in the system's file manager and reports launch errors.
pub fn reveal_path_blocking(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        win32::run_on_sta("patchwork-shell-reveal-sta", {
            let path = path.to_path_buf();
            move || win32::reveal_path(&path)
        })
    }
    #[cfg(not(windows))]
    {
        let cmd = if cfg!(target_os = "macos") {
            let mut cmd = crate::platform::host_command("open");
            cmd.arg("-R").arg(path);
            cmd
        } else {
            let folder = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(path)
            };
            let mut cmd = crate::platform::host_command("xdg-open");
            cmd.arg(folder);
            cmd
        };
        spawn_detached(cmd)
    }
}

/// Opens `url` in the system's default browser or handler and reports launch errors.
pub fn open_url_blocking(url: &str) -> std::io::Result<()> {
    if url.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "URL is empty",
        ));
    }
    #[cfg(windows)]
    {
        win32::run_on_sta("patchwork-shell-url-sta", {
            let url = url.to_owned();
            move || win32::open_url(&url)
        })
    }
    #[cfg(not(windows))]
    {
        let mut cmd = if cfg!(target_os = "macos") {
            crate::platform::host_command("open")
        } else {
            crate::platform::host_command("xdg-open")
        };
        cmd.arg(url);
        spawn_detached(cmd)
    }
}

#[cfg(not(windows))]
fn spawn_detached(mut cmd: std::process::Command) -> std::io::Result<()> {
    let mut child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(windows)]
mod win32 {
    #![expect(
        unsafe_code,
        reason = "Windows Shell opening and Explorer selection require COM and shell32 FFI"
    )]

    use std::path::{Path, PathBuf};

    use windows::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize, IBindCtx,
    };
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        ILFindLastID, ILFree, SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteW,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR};

    /// Initializes COM as an STA on the current thread and uninitializes it on drop.
    struct ComSta {
        initialized: bool,
    }

    impl ComSta {
        fn enter() -> Self {
            // SAFETY: Called on a freshly spawned OS thread with no prior COM apartment.
            let hr =
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            Self {
                initialized: hr.is_ok(),
            }
        }
    }

    impl Drop for ComSta {
        fn drop(&mut self) {
            if self.initialized {
                // SAFETY: Paired with a successful `CoInitializeEx` on this same thread.
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    /// An owned shell item identifier list allocated by `SHParseDisplayName`.
    struct Pidl(*mut ITEMIDLIST);

    impl Pidl {
        fn parse(path: &str) -> std::io::Result<Self> {
            let wide = HSTRING::from(path);
            let mut raw = std::ptr::null_mut();
            // SAFETY: `wide` is null-terminated UTF-16 and `raw` is a valid out-pointer.
            // On success, `SHParseDisplayName` allocates `raw`, which `Drop` frees with `ILFree`.
            unsafe {
                SHParseDisplayName(&wide, None::<&IBindCtx>, &mut raw, 0, None)
                    .map_err(std::io::Error::other)?;
            }
            if raw.is_null() {
                return Err(std::io::Error::other(format!(
                    "SHParseDisplayName returned null for {path}"
                )));
            }
            Ok(Self(raw))
        }
    }

    impl Drop for Pidl {
        fn drop(&mut self) {
            // SAFETY: `self.0` was allocated by `SHParseDisplayName` and is freed once here.
            unsafe {
                ILFree(Some(self.0.cast_const()));
            }
        }
    }

    /// Runs `f` inside an STA COM apartment on the current thread. Must only be called on a fresh
    /// OS thread spawned by this module.
    pub(super) fn in_sta<F>(f: F) -> std::io::Result<()>
    where
        F: FnOnce() -> std::io::Result<()>,
    {
        let _com = ComSta::enter();
        f()
    }

    /// Runs `f` on a fresh OS thread with an STA COM apartment so callers on GPUI's implicit-MTA
    /// threadpool or any already-MTA worker thread never invoke shell APIs from an MTA.
    pub(super) fn run_on_sta<F>(name: &str, f: F) -> std::io::Result<()>
    where
        F: FnOnce() -> std::io::Result<()> + Send + 'static,
    {
        let handle = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || in_sta(f))?;
        match handle.join() {
            Ok(result) => result,
            Err(_) => Err(std::io::Error::other(
                "Windows shell helper thread panicked",
            )),
        }
    }

    /// Formats `path` for Windows Shell APIs: resolves relative paths when possible, strips any
    /// `\\?\` verbatim prefix, and converts forward slashes to backslashes.
    fn shell_path(path: &Path) -> PathBuf {
        let resolved = if path.is_absolute() {
            path.to_path_buf()
        } else {
            super::super::paths::canonicalize(path)
                .or_else(|_| std::env::current_dir().map(|cwd| cwd.join(path)))
                .unwrap_or_else(|_| path.to_path_buf())
        };
        let stripped = super::super::paths::without_verbatim(&resolved)
            .unwrap_or_else(|| resolved.to_string_lossy().into_owned());
        PathBuf::from(stripped.replace('/', "\\"))
    }

    fn shell_execute(target: &str) -> std::io::Result<()> {
        let wide = HSTRING::from(target);
        // SAFETY: Runs inside `run_on_sta` with an STA COM apartment; `wide` stays alive for the
        // duration of `ShellExecuteW` and null `lpOperation` selects the shell's default verb.
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR::null(),
                &wide,
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        let code = result.0.addr();
        if code > 32 {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "ShellExecuteW failed with code {code}"
            )))
        }
    }

    fn spawn_explorer(target: &str) -> std::io::Result<()> {
        crate::platform::host_command("explorer.exe")
            .arg(target)
            .spawn()
            .map(drop)
    }

    pub(super) fn open_path(path: &Path) -> std::io::Result<()> {
        let normalized = shell_path(path);
        let target = normalized.to_string_lossy();
        match shell_execute(&target) {
            Ok(()) => Ok(()),
            Err(err) if normalized.is_dir() => spawn_explorer(&target).or(Err(err)),
            Err(err) => Err(err),
        }
    }

    pub(super) fn reveal_path(path: &Path) -> std::io::Result<()> {
        let normalized = shell_path(path);
        let Some(parent) = normalized.parent().filter(|p| !p.as_os_str().is_empty()) else {
            return open_path(&normalized);
        };
        let parent_text = parent.to_string_lossy();
        let item_text = normalized.to_string_lossy();
        if select_in_explorer(&parent_text, &item_text).is_ok() {
            return Ok(());
        }
        // If the item cannot be parsed or selected (for example, it was just removed or lies on a
        // virtual path), open its parent folder instead of failing silently.
        open_path(parent)
    }

    fn select_in_explorer(parent: &str, item: &str) -> std::io::Result<()> {
        let parent_pidl = Pidl::parse(parent)?;
        let item_pidl = Pidl::parse(item)?;
        // SAFETY: `item_pidl.0` is a valid non-null PIDL whose lifetime covers `items`.
        let child = unsafe { ILFindLastID(item_pidl.0.cast_const()) };
        if child.is_null() {
            return Err(std::io::Error::other("ILFindLastID returned null"));
        }
        let items = [child.cast_const()];
        // SAFETY: `parent_pidl.0` and `child` are valid PIDLs and this thread holds an STA COM
        // apartment.
        unsafe { SHOpenFolderAndSelectItems(parent_pidl.0.cast_const(), Some(items.as_slice()), 0) }
            .map_err(std::io::Error::other)
    }

    pub(super) fn open_url(url: &str) -> std::io::Result<()> {
        shell_execute(url)
    }
}
