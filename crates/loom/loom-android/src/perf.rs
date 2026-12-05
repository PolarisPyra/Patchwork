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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_reads_the_latest_frames() {
        let mut times = FrameTimes::default();
        for ms in 1..=100 {
            times.record(Duration::from_millis(ms));
        }
        let text = times.summary();
        assert!(text.starts_with("Frames: 100 made, 84 over 16ms"), "{text}");
        assert!(text.contains("median 50.0ms"), "{text}");
        assert!(text.contains("p95 95.0ms"), "{text}");
        assert!(text.contains("longest 100.0ms"), "{text}");
    }

    #[test]
    fn only_the_latest_frames_are_kept() {
        let mut times = FrameTimes::default();
        for _ in 0..KEPT_FRAMES {
            times.record(Duration::from_millis(40));
        }
        for _ in 0..KEPT_FRAMES {
            times.record(Duration::from_millis(2));
        }
        let text = times.summary();
        assert!(
            text.contains(&format!("{} made", KEPT_FRAMES * 2)),
            "{text}"
        );
        assert!(text.contains("longest 2.0ms"), "{text}");
    }

    #[test]
    fn no_frames_reads_as_zero() {
        assert!(FrameTimes::default().summary().contains("0 made"));
    }
}
