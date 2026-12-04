//! Patchwork's spinner as a gpui-kit component: a faint ring with a quarter arc running around it.

// Rust guideline compliant 2026-11-28

use std::f32::consts::TAU;
use std::sync::OnceLock;
use std::time::Instant;

use gpui::component::{Sizable, Size};
use gpui::{App, Hsla, PathBuilder, Pixels, Point, Role, Window, canvas, div, point, prelude::*, px};

/// How long the arc takes to run once around the ring, in seconds.
const LAP: f32 = 0.8;

/// A steady loading spinner, used like gpui-kit's own:
/// `Spinner::new().with_size(px(12.)).color(t.text_muted)`.
///
/// Every spinner's lap counts from the app's start, so all of them turn in step however late
/// each appears. Nothing rotates, so the ring keeps its pixels. With reduced motion on, the arc
/// stands still and asks for no frames.
#[derive(Debug, IntoElement)]
pub struct Spinner {
    size: Size,
    color: Option<Hsla>,
}

impl Spinner {
    /// A spinner the size of a medium icon, in the text's colour.
    #[must_use]
    pub fn new() -> Self {
        Self {
            size: Size::Medium,
            color: None,
        }
    }

    /// Draws the spinner in `color`.
    #[must_use]
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Sizable for Spinner {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

/// The spinner's width in pixels for `size`, matching the kit's icon sizes.
fn side(size: Size) -> f32 {
    match size {
        Size::Size(px) => px.as_f32(),
        Size::XSmall => 12.,
        Size::Small => 14.,
        Size::Medium => 16.,
        Size::Large => 24.,
    }
}

/// How far round the ring the arc starts, `elapsed` seconds after the app's start.
fn lap_at(elapsed: f32) -> f32 {
    (elapsed / LAP).fract()
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        static START: OnceLock<Instant> = OnceLock::new();
        let start = *START.get_or_init(Instant::now);
        let size = side(self.size);
        let color = self.color.unwrap_or_else(|| window.text_style().color);
        let ring = canvas(
            |_, _, _| {},
            move |bounds, (), window: &mut Window, cx: &mut App| {
                let still = cx.reduce_motion();
                if !still {
                    window.request_animation_frame();
                }
                let scale = size / 24.;
                let radius = 9. * scale;
                let center = bounds.center();
                let at = |turn: f32| {
                    let angle = turn * TAU;
                    point(
                        center.x + px(radius * angle.cos()),
                        center.y + px(radius * angle.sin()),
                    )
                };
                let r = point(px(radius), px(radius));
                let width = px(3. * scale);
                let mut ring = PathBuilder::stroke(width);
                ring.move_to(at(0.));
                ring.arc_to(r, px(0.), false, true, at(0.5));
                ring.arc_to(r, px(0.), false, true, at(0.));
                if let Ok(path) = ring.build() {
                    window.paint_path(path, color.opacity(0.25));
                }
                let from = if still {
                    0.75
                } else {
                    lap_at(start.elapsed().as_secs_f32())
                };
                let to = from + 0.25;
                let mut arc = PathBuilder::stroke(width);
                arc.move_to(at(from));
                arc.arc_to(r, px(0.), false, true, at(to));
                if let Ok(path) = arc.build() {
                    window.paint_path(path, color);
                }
                for end in [at(from), at(to)] {
                    paint_cap(end, px(1.5 * scale), color, window);
                }
            },
        )
        .size(px(size))
        .flex_none();
        div()
            .id("spinner")
            .role(Role::ProgressIndicator)
            .aria_label("Loading")
            .flex_none()
            .child(ring)
    }
}

/// A round cap of radius `r` at `c`, closing one end of the arc.
fn paint_cap(c: Point<Pixels>, r: Pixels, color: Hsla, window: &mut Window) {
    let mut cap = PathBuilder::fill();
    cap.move_to(point(c.x + r, c.y));
    cap.arc_to(point(r, r), px(0.), false, true, point(c.x - r, c.y));
    cap.arc_to(point(r, r), px(0.), false, true, point(c.x + r, c.y));
    if let Ok(path) = cap.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arc_laps_every_lap_length() {
        assert!(lap_at(0.).abs() < f32::EPSILON);
        assert!((lap_at(LAP / 2.) - 0.5).abs() < 1e-5);
        assert!(lap_at(LAP * 3.).abs() < 1e-4 || (lap_at(LAP * 3.) - 1.).abs() < 1e-4);
    }

    #[test]
    fn named_sizes_match_the_kits_icons() {
        assert!((side(Size::Size(px(12.))) - 12.).abs() < f32::EPSILON);
        assert!((side(Size::Medium) - 16.).abs() < f32::EPSILON);
        assert!(side(Size::XSmall) < side(Size::Large));
    }
}
