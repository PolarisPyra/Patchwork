//! The frame-rate HUD: a small card over the screens with the frames a second the app draws, the
//! time each takes, the panel's rate and a graph of the last few seconds.
//!
//! Settings turns it on. A finger drags it anywhere on the screen, and it stays where it was
//! left, between launches too.

// Rust guideline compliant 2026-10-09

mod measure;
mod render;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::{Bounds, Context, Pixels, Point, Size, Task, TouchDragEvent, TouchPhase, Window};
use patchwork_mobile_settings::hud::Hud;

use measure::{clamp, rate};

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
/// changes, so a still screen counts just the HUD's own few frames and a blinking cursor's.
const IDLE: u64 = 8;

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
