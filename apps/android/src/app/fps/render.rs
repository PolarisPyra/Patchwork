//! Drawing the HUD: the rate, the frame time, the panel's rate and the graph.

// Rust guideline compliant 2026-10-09

use gpui::component::{h_flex, v_flex};
use gpui::{
    Bounds, Context, DispatchPhase, InteractiveElement as _, TouchDragEvent, IntoElement,
    ParentElement as _, Render, Styled as _, Window, canvas, div, point, px, size,
};
use patchwork_design_theme::{font_mono, fs_xs, theme};
use patchwork_mobile_settings::hud::Hud;

use super::measure::{clamp, frame_ms, health, low};
use super::{FpsMeter, GRAPH, HISTORY, IDLE, MARGIN, SIZE};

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
