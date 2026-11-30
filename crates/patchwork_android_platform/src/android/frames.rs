//! Counts the frames the window presents, and holds Android's first look at a new surface until
//! one is on it.
//!
//! Android removes the launch splash as soon as the activity says its window is drawn. A
//! `NativeActivity` says so the moment its `onNativeWindowRedrawNeeded` callback returns, long
//! before the first Vulkan frame, so the launcher showed through between the two. The manifest
//! names [`Patchwork_onCreate`] as the activity's entry point; it hands the activity to
//! `android-activity` and then wraps that callback so it returns once a frame is presented.

// Rust guideline compliant 2026-10-09

use std::ffi::c_void;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The longest Android's UI thread waits for a frame, so a window that never draws cannot hang it.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// How many frames the window has presented since the process started.
static PRESENTED: Mutex<u64> = Mutex::new(0);

/// Wakes the UI thread waiting in [`redraw_needed`] when a frame is presented.
static DRAWN: Condvar = Condvar::new();

/// The callback `android-activity` installed for `onNativeWindowRedrawNeeded`.
static FORWARD: Mutex<Option<RedrawNeeded>> = Mutex::new(None);

/// The type of `ANativeActivityCallbacks::onNativeWindowRedrawNeeded`.
type RedrawNeeded =
    unsafe extern "C" fn(*mut ndk_sys::ANativeActivity, *mut ndk_sys::ANativeWindow);

/// Returns how many frames the window has presented since the process started.
#[must_use]
pub fn presented() -> u64 {
    *PRESENTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Records that a frame reached the window, and wakes a redraw waiting for it.
pub(crate) fn mark_presented() {
    *PRESENTED.lock().unwrap_or_else(PoisonError::into_inner) += 1;
    DRAWN.notify_all();
}

unsafe extern "C" {
    /// `android-activity`'s entry point, which sets up its glue and starts `android_main`.
    fn ANativeActivity_onCreate(
        activity: *mut ndk_sys::ANativeActivity,
        saved_state: *const c_void,
        saved_state_size: usize,
    );
}

/// The activity's entry point, named by `android.app.func_name` in the manifest.
///
/// It runs `android-activity`'s own entry point, then puts [`redraw_needed`] in front of the
/// redraw callback that one installed.
///
/// # Safety
///
/// Android's `NativeActivity` calls it on its UI thread with a live activity, as it would call
/// `ANativeActivity_onCreate`. Nothing else may call it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Patchwork_onCreate(
    activity: *mut ndk_sys::ANativeActivity,
    saved_state: *const c_void,
    saved_state_size: usize,
) {
    // SAFETY: the arguments are the ones Android passed us for `ANativeActivity_onCreate`.
    unsafe { ANativeActivity_onCreate(activity, saved_state, saved_state_size) };
    // SAFETY: `activity` and its callback table are live while `onCreate` runs, and only this UI
    // thread touches the table.
    unsafe {
        if activity.is_null() || (*activity).callbacks.is_null() {
            return;
        }
        let callbacks = (*activity).callbacks;
        *FORWARD.lock().unwrap_or_else(PoisonError::into_inner) =
            (*callbacks).onNativeWindowRedrawNeeded;
        (*callbacks).onNativeWindowRedrawNeeded = Some(redraw_needed);
    }
}

/// Asks for a frame as `android-activity` does, then waits until one is presented, for at most
/// [`LONGEST_WAIT`]. Android reports the window drawn, and drops the splash, when this returns.
unsafe extern "C" fn redraw_needed(
    activity: *mut ndk_sys::ANativeActivity,
    window: *mut ndk_sys::ANativeWindow,
) {
    let before = presented();
    let forward = *FORWARD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(forward) = forward {
        // SAFETY: Android's own arguments, passed on to the callback that was installed for them.
        unsafe { forward(activity, window) };
    }
    let deadline = Instant::now() + LONGEST_WAIT;
    let mut count = PRESENTED.lock().unwrap_or_else(PoisonError::into_inner);
    while *count == before {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            log::warn!("no frame within {LONGEST_WAIT:?} of a redraw; letting Android go on");
            return;
        };
        count = DRAWN
            .wait_timeout(count, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}
