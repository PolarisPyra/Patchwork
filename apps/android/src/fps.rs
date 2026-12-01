//! The frame-rate HUD: a small card over the screens with the frames a second the app draws, the
//! time each takes, the panel's rate and a graph of the last few seconds.
//!
//! Settings turns it on. A finger drags it anywhere on the screen, and it stays where it was
//! left, between launches too.

// Rust guideline compliant 2026-10-09

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::component::{h_flex, v_flex};
use gpui::{
    Bounds, Context, DispatchPhase, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Point, Render, Size, Styled as _, Task, TouchDragEvent, TouchPhase, Window, canvas,
    div, point, px, size,
};
use patchwork_design_theme::{Theme, font_mono, fs_xs, theme};
use patchwork_mobile::hud::Hud;

/// How often the HUD counts again.
const SAMPLE: Duration = Duration::from_millis(250);
/// How many counts the graph shows: the last eight seconds.
const HISTORY: usize = 32;
/// The HUD's size.
const SIZE: Size<f32> = Size {
    width: 156.,
    height: 84.,
};
/// The graph's height.
const GRAPH: f32 = 24.;
/// The gap the HUD keeps from the screen's edges when it is not dragged.
const MARGIN: f32 = 8.;
/// The rate at or below which the app is idle rather than slow: gpui draws only when something
/// changes, so a still screen counts just the HUD's own few frames.
const IDLE: u64 = 5;

/// A finger dragging the HUD: where it holds the card, from the card's corner, and the corner now.
#[derive(Debug, Clone, Copy)]
struct Drag {
    grab: Point<Pixels>,
    at: Point<Pixels>,
}

/// Counts the frames drawn each [`SAMPLE`] and draws them as the HUD.
#[derive(Debug)]
pub struct FpsMeter {
    /// The frames presented and the time at the last count.
    last: (u64, Instant),
    /// The rates counted, oldest first, at most [`HISTORY`].
    rates: VecDeque<u64>,
    /// The panel's refresh rate at the last count.
    hz: f64,
    /// The finger dragging the HUD, while one is.
    drag: Option<Drag>,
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
            rates: VecDeque::with_capacity(HISTORY),
            hz: panel_hz(),
            drag: None,
            _tick: tick,
        }
    }

    /// Counts the frames since the last sample. Hidden, the HUD keeps counting but draws nothing,
    /// so it adds no frames of its own.
    fn sample(&mut self, cx: &mut Context<'_, Self>) {
        let now = (presented(), Instant::now());
        let fps = rate(now.0.saturating_sub(self.last.0), now.1 - self.last.1);
        self.last = now;
        self.hz = panel_hz();
        if self.rates.len() == HISTORY {
            self.rates.pop_front();
        }
        self.rates.push_back(fps);
        if Hud::get(cx).shown {
            cx.notify();
        }
    }

    /// Takes a finger's drag on the HUD at `bounds`: one that starts on it moves it, and where it
    /// lets go becomes the HUD's place.
    fn on_drag(
        &mut self,
        event: &TouchDragEvent,
        bounds: Bounds<Pixels>,
        area: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match (event.phase, self.drag) {
            (TouchPhase::Started, _) if bounds.contains(&event.start_position) => {
                // Claims the touch, so it is a drag of the HUD and not a tap or a scroll.
                window.prevent_default();
                cx.stop_propagation();
                self.drag = Some(Drag {
                    grab: event.start_position - bounds.origin,
                    at: bounds.origin,
                });
            }
            (TouchPhase::Moved, Some(drag)) => {
                cx.stop_propagation();
                self.drag = Some(Drag {
                    at: clamp(event.position - drag.grab, area),
                    ..drag
                });
            }
            (TouchPhase::Ended | TouchPhase::Cancelled, Some(drag)) => {
                cx.stop_propagation();
                self.drag = None;
                let at = clamp(event.position - drag.grab, area);
                Hud::set(
                    Hud {
                        at: Some(at),
                        ..Hud::get(cx)
                    },
                    cx,
                );
            }
            _ => return,
        }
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

/// The milliseconds one frame takes at `fps`, or none while nothing draws.
fn frame_ms(fps: u64) -> Option<f64> {
    #[expect(clippy::cast_precision_loss, reason = "a frame rate is small")]
    (fps > 0).then(|| 1000.0 / fps as f64)
}

/// The lowest rate counted while the app was drawing, leaving out the idle counts.
fn low(rates: &VecDeque<u64>) -> Option<u64> {
    rates.iter().copied().filter(|&r| r > IDLE).min()
}

/// Where the HUD's corner may go so all of it stays inside `area`.
fn clamp(at: Point<Pixels>, area: Bounds<Pixels>) -> Point<Pixels> {
    let max = area.bottom_right() - point(px(SIZE.width), px(SIZE.height));
    point(
        at.x.min(max.x).max(area.origin.x),
        at.y.min(max.y).max(area.origin.y),
    )
}

/// How well a rate keeps up with the panel at `hz`: the success color near it, a warning below
/// three quarters of it, and the danger color below half. An idle rate is muted, as nothing is slow.
fn health(fps: u64, hz: f64, t: &Theme) -> Hsla {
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        // The screens sit between the status bar and the gesture bar, and so does the HUD.
        let safe = window.insets().effective();
        let viewport = window.viewport_size();
        let area = Bounds::new(
            point(safe.left + px(MARGIN), safe.top + px(MARGIN)),
            size(
                viewport.width - safe.left - safe.right - px(2. * MARGIN),
                viewport.height - safe.top - safe.bottom - px(2. * MARGIN),
            ),
        );
        let at = self.drag.map_or_else(
            || {
                let kept = Hud::get(cx)
                    .at
                    .unwrap_or_else(|| point(area.origin.x, area.bottom() - px(SIZE.height)));
                clamp(kept, area)
            },
            |drag| drag.at,
        );
        let fps = self.rates.back().copied().unwrap_or(0);
        let low = low(&self.rates).map_or_else(|| "–".to_string(), |low| low.to_string());
        let ms = frame_ms(fps)
            .filter(|_| fps > IDLE)
            .map_or_else(|| "idle".to_string(), |ms| format!("{ms:.1} ms"));
        let hz = self.hz.round();
        let top = f64::max(hz, 1.0);
        let bars = (0..HISTORY).map(|i| {
            // The graph fills from the right, so the newest count is always at the edge.
            let index = (i + self.rates.len()).checked_sub(HISTORY);
            let rate = index.and_then(|i| self.rates.get(i).copied());
            #[expect(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                reason = "a frame rate is small"
            )]
            let height = rate.map_or(0.0, |r| {
                ((r as f64 / top).min(1.0) * f64::from(GRAPH)) as f32
            });
            div()
                .flex_1()
                .h(px(height.max(1.0)))
                .rounded_t(px(1.))
                .bg(rate.map_or(t.border, |r| {
                    if r <= IDLE {
                        t.border
                    } else {
                        health(r, self.hz, &t)
                    }
                }))
        });
        let this = cx.entity().downgrade();
        let bounds = Bounds::new(at, size(px(SIZE.width), px(SIZE.height)));
        let watcher = canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let this = this.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = this.update(cx, |meter, cx| {
                        meter.on_drag(event, bounds, area, window, cx);
                    });
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let dragging = self.drag.is_some();
        div()
            .id("fps-hud")
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(px(SIZE.width))
            .h(px(SIZE.height))
            .p_2()
            .rounded(px(12.))
            .bg(t.bg_elevated.opacity(0.92))
            .border_1()
            .border_color(if dragging { t.border_strong } else { t.border })
            .shadow_lg()
            .occlude()
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(
                v_flex()
                    .size_full()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_baseline()
                            .justify_between()
                            .child(
                                h_flex()
                                    .items_baseline()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .text_color(health(fps, self.hz, &t))
                                            .child(fps.to_string()),
                                    )
                                    .child("fps"),
                            )
                            .child(format!("{hz} Hz")),
                    )
                    .child(h_flex().items_end().gap(px(1.)).h(px(GRAPH)).children(bars))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(ms)
                            .child(format!("low {low}")),
                    ),
            )
            .child(watcher)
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
