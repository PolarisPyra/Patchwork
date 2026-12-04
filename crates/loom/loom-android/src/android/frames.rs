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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The longest Android's UI thread waits for a frame, so a window that never draws cannot hang it.
const LONGEST_WAIT: Duration = Duration::from_secs(1);

/// How many frames the window has presented since the process started.
static PRESENTED: Mutex<Presented> = Mutex::new(Presented { count: 0, inset: 0 });

#[derive(Debug, Clone, Copy)]
struct Presented {
    count: u64,
    inset: u64,
}

static APPLIED_INSET: AtomicU64 = AtomicU64::new(0);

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
    PRESENTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .count
}

/// Records that a frame reached the window, and wakes a redraw waiting for it.
pub(crate) fn mark_presented() {
    let mut presented = PRESENTED.lock().unwrap_or_else(PoisonError::into_inner);
    presented.count += 1;
    presented.inset = presented.inset.max(APPLIED_INSET.load(Ordering::Acquire));
    drop(presented);
    DRAWN.notify_all();
}

pub(crate) fn mark_inset_applied(sequence: u64, changed: bool) {
    APPLIED_INSET.fetch_max(sequence, Ordering::AcqRel);
    if !changed {
        let mut presented = PRESENTED.lock().unwrap_or_else(PoisonError::into_inner);
        presented.inset = presented.inset.max(sequence);
        drop(presented);
        DRAWN.notify_all();
    }
}

/// Waits until a frame that drew inset update `sequence` is presented, or until `deadline`.
///
/// Returns whether such a frame arrived in time.
pub(crate) fn wait_inset_presented(sequence: u64, deadline: Instant) -> bool {
    let mut presented = PRESENTED.lock().unwrap_or_else(PoisonError::into_inner);
    while presented.inset < sequence {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            return false;
        };
        presented = DRAWN
            .wait_timeout(presented, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
    true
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
    let mut presented = PRESENTED.lock().unwrap_or_else(PoisonError::into_inner);
    while presented.count == before {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            log::warn!("no frame within {LONGEST_WAIT:?} of a redraw; letting Android go on");
            return;
        };
        presented = DRAWN
            .wait_timeout(presented, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}
