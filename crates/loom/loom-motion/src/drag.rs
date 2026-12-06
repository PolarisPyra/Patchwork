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
