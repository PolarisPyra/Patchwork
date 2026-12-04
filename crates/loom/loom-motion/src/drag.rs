use std::collections::VecDeque;
use std::time::Duration;

const WINDOW: Duration = Duration::from_millis(100);
const MAX_SAMPLES: usize = 20;
/// A gap between samples beyond which the pointer counts as having stopped in between.
const GAP: Duration = Duration::from_millis(40);

/// Estimates a pointer's speed from its recent positions by a least-squares line fit.
///
/// The fit covers the last 100 ms, at most 20 samples, walking back from the newest and stopping
/// at the first gap over 40 ms. A sample at the same time as the one before replaces it. When the
/// last two samples are more than 40 ms apart, the pointer stopped between them and the speed is 0.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VelocityTracker {
    samples: VecDeque<(Duration, f32)>,
}

impl VelocityTracker {
    /// Records `position` at `time`, measured from any fixed start.
    pub fn add(&mut self, time: Duration, position: f32) {
        if self.samples.back().is_some_and(|(last, _)| time < *last) {
            self.samples.clear();
        }
        if self.samples.back().is_some_and(|(last, _)| time == *last) {
            self.samples.pop_back();
        }
        while self.samples.len() >= MAX_SAMPLES
            || self
                .samples
                .front()
                .is_some_and(|(first, _)| time.saturating_sub(*first) > WINDOW)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((time, position));
    }

    /// Speed in units a second, or 0 with fewer than two samples joined by gaps of 40 ms or less.
    #[must_use]
    pub fn velocity(&self) -> f32 {
        let Some(&(latest, _)) = self.samples.back() else {
            return 0.;
        };
        let mut newer = latest;
        let mut buffer = [(0., 0.); MAX_SAMPLES];
        let mut count = 0;
        for (t, p) in self.samples.iter().rev() {
            if newer.saturating_sub(*t) > GAP {
                break;
            }
            newer = *t;
            buffer[count] = (-latest.saturating_sub(*t).as_secs_f32(), *p);
            count += 1;
        }
        let points = &buffer[..count];
        if points.len() < 2 {
            return 0.;
        }
        #[expect(clippy::cast_precision_loss, reason = "at most twenty samples")]
        let n = points.len() as f32;
        let mean_t = points.iter().map(|(t, _)| t).sum::<f32>() / n;
        let mean_p = points.iter().map(|(_, p)| p).sum::<f32>() / n;
        let (cov, var) = points.iter().fold((0., 0.), |(cov, var), (t, p)| {
            let dt = t - mean_t;
            (cov + dt * (p - mean_p), var + dt * dt)
        });
        if var <= f32::EPSILON { 0. } else { cov / var }
    }

    /// Speed in units a second at `now`: 0 once the pointer has held still for more than
    /// 40 ms since its last sample.
    #[must_use]
    pub fn velocity_at(&self, now: Duration) -> f32 {
        match self.samples.back() {
            Some((last, _)) if now.saturating_sub(*last) <= GAP => self.velocity(),
            _ => 0.,
        }
    }

    pub fn reset(&mut self) {
        self.samples.clear();
    }
}

/// One axis of a drag: where it began, how far it has gone, and how fast.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drag {
    origin: f32,
    current: f32,
    tracker: VelocityTracker,
}

impl Drag {
    #[must_use]
    pub fn start(time: Duration, position: f32) -> Self {
        let mut tracker = VelocityTracker::default();
        tracker.add(time, position);
        Self {
            origin: position,
            current: position,
            tracker,
        }
    }

    pub fn update(&mut self, time: Duration, position: f32) {
        self.current = position;
        self.tracker.add(time, position);
    }

    #[must_use]
    pub fn translation(&self) -> f32 {
        self.current - self.origin
    }

    /// Ends the drag at `now`, giving its translation and release speed: 0 once the pointer
    /// has held still for more than 40 ms since its last sample.
    #[must_use]
    pub fn end(self, now: Duration) -> (f32, f32) {
        (self.translation(), self.tracker.velocity_at(now))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Drag, VelocityTracker};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn steady_motion_reads_its_speed() {
        let mut tracker = VelocityTracker::default();
        assert!(tracker.velocity().abs() < f32::EPSILON);
        for i in 0..10 {
            #[expect(clippy::cast_precision_loss, reason = "small test values")]
            tracker.add(ms(i * 10), i as f32 * 5.);
        }
        assert!(
            (tracker.velocity() - 500.).abs() < 1.,
            "{}",
            tracker.velocity()
        );
        tracker.add(ms(400), 45.);
        assert!(tracker.velocity().abs() < f32::EPSILON);
        tracker.add(ms(10), 0.);
        tracker.reset();
        assert!(tracker.velocity().abs() < f32::EPSILON);
    }

    #[test]
    fn sample_history_remains_bounded_and_keeps_recent_speed() {
        let mut tracker = VelocityTracker::default();
        for i in 0..30 {
            #[expect(clippy::cast_precision_loss, reason = "small test values")]
            tracker.add(ms(i), i as f32);
        }
        assert_eq!(tracker.samples.len(), super::MAX_SAMPLES);
        assert_eq!(tracker.samples.front().map(|(time, _)| *time), Some(ms(10)));
        assert!((tracker.velocity() - 1000.).abs() < 1.);
    }

    #[test]
    fn a_gap_over_forty_ms_before_the_last_sample_reads_still() {
        let mut tracker = VelocityTracker::default();
        tracker.add(ms(0), 0.);
        tracker.add(ms(10), 40.);
        tracker.add(ms(20), 80.);
        tracker.add(ms(70), 105.);
        assert!(
            tracker.velocity().abs() < f32::EPSILON,
            "{}",
            tracker.velocity()
        );
        tracker.add(ms(100), 120.);
        assert!(
            (tracker.velocity() - 500.).abs() < 1.,
            "{}",
            tracker.velocity()
        );
    }

    #[test]
    fn a_repeated_time_replaces_its_sample_and_a_pause_reads_still() {
        let mut tracker = VelocityTracker::default();
        tracker.add(ms(0), 0.);
        tracker.add(ms(10), 5.);
        tracker.add(ms(10), 10.);
        assert!(
            (tracker.velocity() - 1000.).abs() < 1.,
            "{}",
            tracker.velocity()
        );
        assert!((tracker.velocity_at(ms(50)) - 1000.).abs() < 1.);
        assert!(tracker.velocity_at(ms(51)).abs() < f32::EPSILON);
        assert!(VelocityTracker::default().velocity_at(ms(0)).abs() < f32::EPSILON);
    }

    #[test]
    fn a_drag_reports_translation_and_release_speed() {
        let mut drag = Drag::start(ms(0), 100.);
        drag.update(ms(16), 90.);
        drag.update(ms(32), 80.);
        assert!((drag.translation() + 20.).abs() < f32::EPSILON);
        let (moved, speed) = drag.end(ms(32));
        assert!((moved + 20.).abs() < f32::EPSILON);
        assert!((speed + 625.).abs() < 1., "{speed}");
    }

    #[test]
    fn the_fit_stops_at_the_first_gap_over_forty_ms_walking_back() {
        let mut tracker = VelocityTracker::default();
        tracker.add(ms(0), 0.);
        tracker.add(ms(10), 100.);
        tracker.add(ms(20), 200.);
        tracker.add(ms(70), 200.);
        tracker.add(ms(80), 210.);
        tracker.add(ms(90), 220.);
        assert!(
            (tracker.velocity() - 1000.).abs() < 1.,
            "{}",
            tracker.velocity()
        );
    }

    #[test]
    fn a_drag_ended_after_a_pause_releases_still() {
        let mut drag = Drag::start(ms(0), 0.);
        drag.update(ms(16), 40.);
        drag.update(ms(32), 80.);
        let (moved, speed) = drag.clone().end(ms(72));
        assert!((moved - 80.).abs() < f32::EPSILON);
        assert!((speed - 2500.).abs() < 1., "{speed}");
        let (_, speed) = drag.end(ms(73));
        assert!(speed.abs() < f32::EPSILON, "{speed}");
    }
}
