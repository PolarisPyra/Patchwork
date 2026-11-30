//! The phone or tablet screen, the only display an activity has.

// Rust guideline compliant 2026-10-09

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, Point, Size};

/// The panel's time between two refreshes, in nanoseconds: 60 Hz until Android says otherwise.
static VSYNC_NANOS: AtomicU64 = AtomicU64::new(16_666_667);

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
