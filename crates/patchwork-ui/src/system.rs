//! System handlers for opening files, revealing paths, and opening URLs.
//!
//! On Windows, `patchwork-app` registers STA-safe Win32 shell handlers via [`set_system_openers`]
//! so calls do not run on GPUI's implicit-MTA threadpool. On other platforms, these delegate
//! directly to GPUI.

use std::path::Path;
use std::sync::OnceLock;

use gpui::App;

/// Platform overrides for opening files, revealing paths, and opening URLs.
#[derive(Clone, Copy)]
pub struct SystemOpeners {
    pub open_path: fn(&Path),
    pub reveal_path: fn(&Path),
    pub open_url: fn(&str),
}

impl std::fmt::Debug for SystemOpeners {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemOpeners").finish_non_exhaustive()
    }
}

static OPENERS: OnceLock<SystemOpeners> = OnceLock::new();

/// Registers platform-specific system openers used by [`open_with_system`], [`reveal_path`], and
/// [`open_url`].
pub fn set_system_openers(openers: SystemOpeners) {
    let _ = OPENERS.set(openers);
}

/// Opens `path` with the system's default application.
pub fn open_with_system(path: &Path, cx: &App) {
    if let Some(openers) = OPENERS.get() {
        (openers.open_path)(path);
    } else {
        cx.open_with_system(path);
    }
}

/// Reveals `path` in the system's file manager.
pub fn reveal_path(path: &Path, cx: &App) {
    if let Some(openers) = OPENERS.get() {
        (openers.reveal_path)(path);
    } else {
        cx.reveal_path(path);
    }
}

/// Opens `url` in the system's default browser or handler.
pub fn open_url(url: &str, cx: &App) {
    if let Some(openers) = OPENERS.get() {
        (openers.open_url)(url);
    } else {
        cx.open_url(url);
    }
}
