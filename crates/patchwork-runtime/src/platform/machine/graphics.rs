//! Which graphics drivers the window's renderer looks at as it starts.

#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Variables that keep the Vulkan loader and the EGL dispatcher off software drivers.
const SET: [&str; 2] = [
    "VK_LOADER_DRIVERS_DISABLE",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
];

/// Variables through which the user already chose drivers; with any of them set, nothing changes.
#[cfg(target_os = "linux")]
const CHOSEN: [&str; 9] = [
    "VK_LOADER_DRIVERS_DISABLE",
    "VK_LOADER_DRIVERS_SELECT",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_ADD_DRIVER_FILES",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
    "__EGL_VENDOR_LIBRARY_DIRS",
    "LIBGL_ALWAYS_SOFTWARE",
    "WGPU_BACKEND",
];

static SKIPPED: AtomicBool = AtomicBool::new(false);

/// Keeps the renderer from loading the software drivers on a computer whose only graphics
/// driver is NVIDIA's own.
///
/// The renderer asks every Vulkan driver for its devices and starts OpenGL beside Vulkan. On
/// such a computer that loads Mesa's software rasterizers, lavapipe and llvmpipe, with LLVM:
/// about 34 MB of the window's memory and a few milliseconds of its start, for devices it never
/// picks over the GPU. NVIDIA's OpenGL stays as the fallback. Nothing changes when another GPU
/// is present, when NVIDIA's libraries do not match its loaded kernel module, as after an update
/// before a reboot, or when the user set any of the loader's own variables. On Linux only.
///
/// Call it before the process starts any other thread: it sets environment variables.
pub fn skip_software_drivers() {
    #[cfg(target_os = "linux")]
    {
        if CHOSEN.iter().any(|name| std::env::var_os(name).is_some()) {
            return;
        }
        let Some(vendor) = nvidia_only() else { return };
        #[expect(
            unsafe_code,
            reason = "setting the environment has only an unsafe interface"
        )]
        #[expect(
            clippy::disallowed_methods,
            reason = "the Vulkan loader and the EGL dispatcher read them inside this process"
        )]
        // SAFETY: called while the process has a single thread, so nothing reads the environment
        // while it changes.
        unsafe {
            std::env::set_var(SET[0], "*lvp*");
            std::env::set_var(SET[1], vendor);
        };
        SKIPPED.store(true, Ordering::Relaxed);
    }
}

/// Removes what [`skip_software_drivers`] set from `cmd`'s environment.
///
/// The programs Patchwork starts choose their drivers as they would without it. Every command is made in
/// [`crate::platform::command`], which calls this.
pub fn unset_for(cmd: &mut std::process::Command) {
    if SKIPPED.load(Ordering::Relaxed) {
        for name in SET {
            cmd.env_remove(name);
        }
    }
}

/// NVIDIA's EGL vendor file, when every GPU runs on NVIDIA's driver and its installed libraries
/// match the loaded kernel module.
#[cfg(target_os = "linux")]
fn nvidia_only() -> Option<PathBuf> {
    let mut cards = 0;
    for entry in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
        let name = entry.file_name();
        let name = name.to_str()?;
        // `card1` is a GPU; `card1-DP-1` is one of its outputs.
        let Some(number) = name.strip_prefix("card") else {
            continue;
        };
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let driver = std::fs::read_link(entry.path().join("device/driver")).ok()?;
        if driver.file_name()? != "nvidia" {
            return None;
        }
        cards += 1;
    }
    if cards == 0 {
        return None;
    }
    let kernel = std::fs::read_to_string("/proc/driver/nvidia/version").ok()?;
    let version =
        kernel.lines().next()?.split_whitespace().find(|word| {
            word.contains('.') && word.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        })?;
    let library = format!("libEGL_nvidia.so.{version}");
    let matched = [
        "/usr/lib",
        "/usr/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
    ]
    .iter()
    .any(|dir| Path::new(dir).join(&library).exists());
    if !matched {
        return None;
    }
    ["/etc/glvnd/egl_vendor.d", "/usr/share/glvnd/egl_vendor.d"]
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| std::fs::read_to_string(path).is_ok_and(|text| text.contains("libEGL_nvidia")))
}
