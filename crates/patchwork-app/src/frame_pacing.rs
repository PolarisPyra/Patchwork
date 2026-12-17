//! Frame pacing, measured from inside the app. With `PATCHWORK_FRAME_TRACE` set, the window is
//! drawn again on every frame, the worst case, and once a second the time between frames is
//! reported to standard error: how many were drawn, the median and slowest gap, and how many
//! missed a 120 Hz frame. Windows' own frame counters need an elevated profiler; this needs none.

use std::time::{Duration, Instant};

use gpui::Window;

/// A frame at 120 Hz.
const BUDGET: Duration = Duration::from_micros(8_333);

/// The gaps seen so far this second.
#[derive(Debug, Default)]
struct Pacing {
    last: Option<Instant>,
    since: Option<Instant>,
    gaps: Vec<Duration>,
}

impl Pacing {
    /// Records a frame drawn at `now`, and reports once a second has passed.
    fn frame(&mut self, now: Instant) {
        if let Some(last) = self.last.replace(now) {
            self.gaps.push(now - last);
        }
        let since = *self.since.get_or_insert(now);
        if now - since < Duration::from_secs(1) || self.gaps.is_empty() {
            return;
        }
        self.gaps.sort_unstable();
        let median = self.gaps[self.gaps.len() / 2];
        let slowest = self.gaps[self.gaps.len() - 1];
        let late = self.gaps.iter().filter(|gap| **gap > BUDGET).count();
        patchwork_startup::frame_report(&format!(
            "frames={} median_gap_us={} max_gap_us={} over_8333us={late}",
            self.gaps.len(),
            median.as_micros(),
            slowest.as_micros(),
        ));
        self.gaps.clear();
        self.since = Some(now);
    }
}

/// Starts measuring when `PATCHWORK_FRAME_TRACE` is set; otherwise does nothing.
pub(crate) fn trace(window: &Window) {
    if patchwork_startup::frame_timer().is_some() {
        next(window, Pacing::default());
    }
}

fn next(window: &Window, mut pacing: Pacing) {
    window.on_next_frame(move |window, _| {
        pacing.frame(Instant::now());
        window.refresh();
        next(window, pacing);
    });
}
