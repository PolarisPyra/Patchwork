//! A small readout over the screens of how many frames a second the app draws, beside the rate
//! the panel refreshes at.

// Rust guideline compliant 2026-10-09

use std::time::{Duration, Instant};

use gpui::{
    Context, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Task, Window, div,
    px,
};
use patchwork_design_theme::{font_mono, fs_xs, theme};

/// How often the readout counts again.
const SAMPLE: Duration = Duration::from_millis(500);

/// Counts the frames drawn each [`SAMPLE`] and shows them as a rate.
#[derive(Debug)]
pub struct FpsMeter {
    /// The frames presented and the time at the last count.
    last: (u64, Instant),
    text: SharedString,
    _tick: Task<()>,
}

impl FpsMeter {
    /// Starts counting.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SAMPLE).await;
                if this.update(cx, FpsMeter::sample).is_err() {
                    break;
                }
            }
        });
        Self {
            last: (presented(), Instant::now()),
            text: SharedString::default(),
            _tick: tick,
        }
    }

    /// Counts the frames since the last sample and shows the rate.
    fn sample(&mut self, cx: &mut Context<'_, Self>) {
        let now = (presented(), Instant::now());
        let fps = rate(now.0.saturating_sub(self.last.0), now.1 - self.last.1);
        self.last = now;
        self.text = format!("{fps} fps · {} Hz", panel_hz().round()).into();
        cx.notify();
    }
}

/// The frames a second that `frames` drawn over `elapsed` make, rounded.
fn rate(frames: u64, elapsed: Duration) -> u64 {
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

#[cfg(target_os = "android")]
fn presented() -> u64 {
    patchwork_android_platform::presented()
}

#[cfg(target_os = "android")]
fn panel_hz() -> f64 {
    patchwork_android_platform::refresh_rate()
}

#[cfg(not(target_os = "android"))]
fn presented() -> u64 {
    0
}

#[cfg(not(target_os = "android"))]
fn panel_hz() -> f64 {
    60.0
}

impl Render for FpsMeter {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = theme(cx);
        div()
            .px_2()
            .py_0p5()
            .rounded_full()
            .bg(t.bg_app.opacity(0.85))
            .border_1()
            .border_color(t.border_tint())
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(self.text.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::rate;

    #[test]
    fn frames_over_a_time_read_as_a_rate() {
        assert_eq!(rate(60, Duration::from_millis(500)), 120);
        assert_eq!(rate(0, Duration::from_millis(500)), 0);
        assert_eq!(rate(5, Duration::ZERO), 0);
    }
}
