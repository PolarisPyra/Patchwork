//! What the HUD reads off its counts: the rate, the time a frame takes, the lowest rate, how
//! well it keeps up, and where the card may stand.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use std::time::Duration;

use gpui::{Bounds, Hsla, Pixels, Point, point, px};
use patchwork_design_theme::Theme;

use super::{IDLE, SIZE};

/// The frames a second that `frames` drawn over `elapsed` make, rounded.
pub(super) fn rate(frames: u64, elapsed: Duration) -> u64 {
    let seconds = elapsed.as_secs_f64();
    if seconds <= 0.0 {
        return 0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "a frame rate is a small positive number"
    )]
    let fps = (frames as f64 / seconds).round() as u64;
    fps
}

/// The milliseconds one frame takes at `fps`, or none while nothing draws.
pub(super) fn frame_ms(fps: u64) -> Option<f64> {
    #[expect(clippy::cast_precision_loss, reason = "a frame rate is small")]
    (fps > 0).then(|| 1000.0 / fps as f64)
}

/// The lowest rate counted while the app was drawing, leaving out the idle counts.
pub(super) fn low(rates: &VecDeque<u64>) -> Option<u64> {
    rates.iter().copied().filter(|&r| r > IDLE).min()
}

/// Where the HUD's corner may go so all of it stays inside `area`.
pub(super) fn clamp(at: Point<Pixels>, area: Bounds<Pixels>) -> Point<Pixels> {
    let max = area.bottom_right() - point(px(SIZE.width), px(SIZE.height));
    point(
        at.x.min(max.x).max(area.origin.x),
        at.y.min(max.y).max(area.origin.y),
    )
}

/// How well a rate keeps up with the panel at `hz`: the success color near it, a warning below
/// three quarters of it, and the danger color below half. An idle rate is muted, as nothing is slow.
pub(super) fn health(fps: u64, hz: f64, t: &Theme) -> Hsla {
    if fps <= IDLE {
        return t.text_muted;
    }
    #[expect(clippy::cast_precision_loss, reason = "a frame rate is small")]
    let share = fps as f64 / hz.max(1.0);
    if share >= 0.75 {
        t.success
    } else if share >= 0.5 {
        t.warning
    } else {
        t.danger
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{Bounds, point, px, size};

    use std::collections::VecDeque;

    use super::{SIZE, clamp, frame_ms, low, rate};

    #[test]
    fn frames_over_a_time_read_as_a_rate() {
        assert_eq!(rate(60, Duration::from_millis(500)), 120);
        assert_eq!(rate(0, Duration::from_millis(500)), 0);
        assert_eq!(rate(5, Duration::ZERO), 0);
    }

    #[test]
    fn a_rate_reads_as_the_time_each_frame_takes() {
        assert_eq!(frame_ms(125), Some(8.0));
        assert_eq!(frame_ms(0), None);
    }

    #[test]
    fn the_low_leaves_out_idle_counts() {
        assert_eq!(low(&VecDeque::from([4, 118, 90, 0, 120])), Some(90));
        assert_eq!(low(&VecDeque::from([4, 3])), None);
    }

    #[test]
    fn the_hud_stays_whole_on_the_screen() {
        let area = Bounds::new(point(px(8.), px(40.)), size(px(400.), px(800.)));
        let inside = point(px(100.), px(200.));
        assert_eq!(clamp(inside, area), inside);
        assert_eq!(clamp(point(px(-50.), px(0.)), area), point(px(8.), px(40.)));
        assert_eq!(
            clamp(point(px(1000.), px(1000.)), area),
            point(px(408. - SIZE.width), px(840. - SIZE.height))
        );
    }
}
