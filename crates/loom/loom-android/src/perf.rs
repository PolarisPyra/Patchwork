//! How long the guest takes to turn a change into a frame for the host, for diagnostics.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use std::time::Duration;

/// How many of the latest frames the summary reads.
const KEPT_FRAMES: usize = 240;
/// A frame that takes longer than this misses a 60 Hz refresh.
const SLOW: Duration = Duration::from_millis(16);

/// The time each recent frame took, from building the view to handing the host its changes.
#[derive(Debug, Default, Clone)]
pub struct FrameTimes {
    recent: VecDeque<Duration>,
    count: u64,
    slow: u64,
}

impl FrameTimes {
    /// Adds a frame that took `took`.
    pub fn record(&mut self, took: Duration) {
        if self.recent.len() == KEPT_FRAMES {
            self.recent.pop_front();
        }
        self.recent.push_back(took);
        self.count += 1;
        if took > SLOW {
            self.slow += 1;
        }
    }

    /// One line: frames made, how many were slow, and the median, 95th percentile and longest
    /// of the latest ones.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut sorted: Vec<Duration> = self.recent.iter().copied().collect();
        sorted.sort_unstable();
        let at = |share: usize| {
            sorted
                .get((sorted.len().saturating_sub(1)) * share / 100)
                .copied()
                .unwrap_or_default()
        };
        format!(
            "Frames: {} made, {} over {}ms; latest {}: median {:.1}ms, p95 {:.1}ms, longest {:.1}ms",
            self.count,
            self.slow,
            SLOW.as_millis(),
            sorted.len(),
            millis(at(50)),
            millis(at(95)),
            millis(sorted.last().copied().unwrap_or_default()),
        )
    }
}

fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
