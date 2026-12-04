//! The phone or tablet screen, the only display an activity has.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, Point, Size};

/// The panel's time between two refreshes, in nanoseconds: 60 Hz until Android says otherwise.
static VSYNC_NANOS: AtomicU64 = AtomicU64::new(16_666_667);

thread_local! {
    static VSYNC_DUE: Cell<bool> = const { Cell::new(false) };
    static VSYNC_SCHEDULED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn reset_vsync() {
    VSYNC_DUE.set(false);
    VSYNC_SCHEDULED.set(false);
}

pub(crate) fn vsync_due() -> bool {
    VSYNC_DUE.get()
}

pub(crate) fn take_vsync() -> bool {
    VSYNC_DUE.replace(false)
}

pub(crate) fn schedule_vsync() -> bool {
    unsafe extern "C" fn on_vsync(_frame_time_nanos: i64, _data: *mut c_void) {
        VSYNC_SCHEDULED.set(false);
        VSYNC_DUE.set(true);
        // SAFETY: `ALooper_forThread` reads the calling thread's looper, returning null if none.
        let looper = unsafe { ndk_sys::ALooper_forThread() };
        if !looper.is_null() {
            // SAFETY: `looper` is non-null and owned by the current thread for the duration of the callback.
            unsafe { ndk_sys::ALooper_wake(looper) };
        }
    }
    if VSYNC_SCHEDULED.get() {
        return true;
    }
    // SAFETY: `AChoreographer_getInstance` returns the calling thread's choreographer or null;
    // `on_vsync` only touches thread-local state and wakes the current thread's looper.
    let choreographer = unsafe { ndk_sys::AChoreographer_getInstance() };
    if choreographer.is_null() {
        return false;
    }
    VSYNC_SCHEDULED.set(true);
    // SAFETY: `choreographer` is non-null and valid on this looper thread; `data` is unused.
    unsafe {
        ndk_sys::AChoreographer_postFrameCallback64(
            choreographer,
            Some(on_vsync),
            std::ptr::null_mut(),
        );
        true
    }
}

/// How long one refresh of the panel lasts: about 8.3 ms on a 120 Hz phone, 16.7 ms on a 60 Hz
/// one. The panel can change rate as it runs, and this follows it.
pub(crate) fn frame_interval() -> Duration {
    Duration::from_nanos(VSYNC_NANOS.load(Ordering::Relaxed))
}

/// Returns how many times a second the panel refreshes now, such as 120.
#[must_use]
pub fn refresh_rate() -> f64 {
    1e9 / VSYNC_NANOS.load(Ordering::Relaxed) as f64
}

/// Starts following the panel's refresh rate for [`frame_interval`]. Call it once, on the
/// thread whose looper the loop polls: Android calls back on that looper, now and on each change.
pub(crate) fn follow_refresh_rate() {
    /// Android's callback with the new time between two refreshes.
    unsafe extern "C" fn changed(period_nanos: i64, _data: *mut c_void) {
        if let Ok(period) = u64::try_from(period_nanos)
            && period > 0
        {
            log::info!("the panel refreshes every {period} ns");
            VSYNC_NANOS.store(period, Ordering::Relaxed);
        }
    }
    // SAFETY: `AChoreographer_getInstance` only reads the calling thread's looper, and returns
    // null when it has none. The callback is a plain function that touches nothing but an atomic,
    // and the null `data` it receives is never read.
    unsafe {
        let choreographer = ndk_sys::AChoreographer_getInstance();
        if choreographer.is_null() {
            log::warn!("no choreographer on this thread; frames stay at 60 Hz");
            return;
        }
        ndk_sys::AChoreographer_registerRefreshRateCallback(
            choreographer,
            Some(changed),
            std::ptr::null_mut(),
        );
    }
}

/// The screen the activity's window fills.
#[derive(Debug, Clone)]
pub(crate) struct AndroidDisplay {
    pub(crate) size: Size<Pixels>,
}

impl PlatformDisplay for AndroidDisplay {
    fn id(&self) -> DisplayId {
        DisplayId::new(0)
    }

    fn uuid(&self) -> anyhow::Result<uuid::Uuid> {
        Ok(uuid::Uuid::nil())
    }

    fn bounds(&self) -> Bounds<Pixels> {
        Bounds::new(Point::default(), self.size)
    }

    fn refresh_interval(&self) -> Option<Duration> {
        Some(frame_interval())
    }
}
