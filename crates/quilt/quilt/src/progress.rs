//! Progress indicators: a bar that fills from the left and a ring that fills clockwise from the
//! top, each easing to a new value and with a looping animation while the amount is unknown.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::f32::consts::PI;
use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Background, Bounds, ElementId, Hsla, Path,
    PathBuilder, Pixels, Role, SharedString, StyleRefinement, Window, canvas, div, ease_in_out,
    point, prelude::*, px, relative,
};
use quilt_swatch::{radius, theme};

use crate::{Sizable, Size, StyledExt as _};

/// How long a new value takes to ease in.
const TRANSITION: Duration = Duration::from_millis(180);

/// One lap of the looping animation shown while the amount is unknown.
const LOADING_LAP: Duration = Duration::from_secs(1);

/// How strongly the track shows, of the fill's color.
const TRACK_OPACITY: f32 = 0.2;

/// Keeps a percentage in \`0..=100\`, reading \`NaN\` as nothing done.
fn clamp_percent(value: f32) -> f32 {
    if value.is_nan() {
        0.
    } else {
        value.clamp(0., 100.)
    }
}

/// The easing of a value change: quick to start and gentle to land.
fn ease_move(progress: f32) -> f32 {
    quilt_seam::cubic_bezier(0.2, 0., 0., 1.)(progress)
}

/// A value easing toward its latest target.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ValueTransition {
    from: f32,
    target: f32,
    started_at: Instant,
}

impl ValueTransition {
    /// Starts at \`value\`, with nothing to ease.
    fn settled(value: f32, now: Instant) -> Self {
        Self {
            from: value,
            target: value,
            started_at: now,
        }
    }

    /// The value at \`now\`, and whether it is still moving.
    fn sample(&self, now: Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.started_at);
        if elapsed >= TRANSITION || (self.from - self.target).abs() < f32::EPSILON {
            return (self.target, false);
        }
        let progress = elapsed.as_secs_f32() / TRANSITION.as_secs_f32();
        (
            self.from + (self.target - self.from) * ease_move(progress),
            true,
        )
    }

    /// Heads for \`target\` from wherever the value is at \`now\`; with \``reduce_motion`\` it jumps.
    fn retarget(&mut self, target: f32, now: Instant, reduce_motion: bool) {
        if (target - self.target).abs() < f32::EPSILON {
            return;
        }
        let from = if reduce_motion {
            target
        } else {
            self.sample(now).0
        };
        *self = Self {
            from,
            target,
            started_at: now,
        };
    }
}

/// The value to draw for \`target\` this frame, eased from the last one the element with \`id\`
/// drew, asking for another frame while it moves.
fn animated_value(id: &ElementId, target: f32, window: &mut Window, cx: &mut App) -> f32 {
    let now = cx.background_executor().now();
    let reduce_motion = cx.reduce_motion();
    let key = ElementId::NamedChild(Arc::new(id.clone()), "value".into());
    let state = window.use_keyed_state(key, cx, |_, _| ValueTransition::settled(target, now));
    let (value, moving) = state.update(cx, |state, _| {
        state.retarget(target, now, reduce_motion);
        state.sample(now)
    });
    if moving {
        window.request_animation_frame();
    }
    value
}

/// A horizontal progress bar.
#[derive(IntoElement)]
pub struct Progress {
    id: ElementId,
    style: StyleRefinement,
    color: Option<Background>,
    value: f32,
    accessibility_label: Option<SharedString>,
    size: Size,
    loading: bool,
}

impl std::fmt::Debug for Progress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Progress")
            .field("id", &self.id)
            .field("value", &self.value)
            .field("size", &self.size)
            .field("loading", &self.loading)
            .finish_non_exhaustive()
    }
}

impl Progress {
    /// An empty bar, in the accent color, at the medium size.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            color: None,
            value: 0.,
            accessibility_label: None,
            size: Size::default(),
            loading: false,
        }
    }

    /// Shows a looping animation in place of the value, for work of unknown length.
    #[must_use]
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Fills the bar with \`color\`; the track is the same color, faint.
    #[must_use]
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(Background::from(color.into()));
        self
    }

    /// How much is done, as a percentage. Values outside \`0..=100\` are clamped and \`NaN\` reads
    /// as \`0\`.
    #[must_use]
    pub fn value(mut self, value: f32) -> Self {
        self.value = clamp_percent(value);
        self
    }

    /// The name assistive technology announces for the bar.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Styled for Progress {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for Progress {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for Progress {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let fill = self.color.unwrap_or_else(|| theme(cx).accent.into());
        let value = self.value;
        let loading = self.loading;
        let reduce_motion = cx.reduce_motion();

        // The caller's corners reach the track and the fill as well as the frame.
        let inner_style = StyleRefinement {
            corner_radii: self.style.corner_radii.clone(),
            ..Default::default()
        };

        let (height, pill_radius) = match self.size {
            Size::XSmall => (px(4.), px(2.)),
            Size::Small => (px(6.), px(3.)),
            Size::Medium => (px(8.), px(4.)),
            Size::Large => (px(10.), px(5.)),
            Size::Size(s) => (s, s / 2.),
        };
        // A pill half its own height, squared off with the rest of the UI when corners are.
        let corner = if radius() == 0. { px(0.) } else { pill_radius };

        let shown = animated_value(&self.id, value, window, cx);

        let indicator = div()
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .bg(fill)
            .rounded(corner)
            .refine_style(&inner_style);
        let indicator = if loading && !reduce_motion {
            indicator
                .with_animation(
                    "progress-loading",
                    Animation::new(LOADING_LAP).repeat(),
                    |this, delta| {
                        let start = relative(ease_in_out(((delta - 0.5) / 0.5).clamp(0., 1.)));
                        let end = relative(ease_in_out(1.0 - delta));
                        this.when(delta > 0.5, |this| this.left(start)).right(end)
                    },
                )
                .into_any_element()
        } else if loading {
            indicator
                .left(relative(0.325))
                .right(relative(0.325))
                .into_any_element()
        } else {
            indicator
                .w(relative((shown / 100.).clamp(0., 1.)))
                .into_any_element()
        };

        div()
            .id(self.id)
            .role(Role::ProgressIndicator)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .when(!loading, |this| this.aria_numeric_value(f64::from(value)))
            .w_full()
            .relative()
            .h(height)
            .rounded(corner)
            .refine_style(&self.style)
            .child(
                div()
                    .absolute()
                    .size_full()
                    .bg(fill.opacity(TRACK_OPACITY))
                    .rounded(corner)
                    .refine_style(&inner_style),
            )
            .child(indicator)
    }
}

/// A circular progress indicator: a faint ring with an arc that grows clockwise from the top.
///
/// Children are centered inside the ring.
#[derive(IntoElement)]
pub struct ProgressCircle {
    id: ElementId,
    style: StyleRefinement,
    color: Option<Hsla>,
    value: f32,
    accessibility_label: Option<SharedString>,
    size: Size,
    children: Vec<AnyElement>,
    loading: bool,
}

impl std::fmt::Debug for ProgressCircle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProgressCircle")
            .field("id", &self.id)
            .field("value", &self.value)
            .field("size", &self.size)
            .field("loading", &self.loading)
            .finish_non_exhaustive()
    }
}

impl ProgressCircle {
    /// An empty ring, in the accent color, at the medium size.
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            color: None,
            value: 0.,
            accessibility_label: None,
            size: Size::default(),
            children: Vec::new(),
            loading: false,
        }
    }

    /// Shows an arc running around the ring in place of the value, for work of unknown length.
    #[must_use]
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Draws the arc in \`color\`; the ring under it is the same color, faint.
    #[must_use]
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// How much is done, as a percentage. Values outside \`0..=100\` are clamped and \`NaN\` reads
    /// as \`0\`.
    #[must_use]
    pub fn value(mut self, value: f32) -> Self {
        self.value = clamp_percent(value);
        self
    }

    /// The name assistive technology announces for the ring.
    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Styled for ProgressCircle {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Sizable for ProgressCircle {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl ParentElement for ProgressCircle {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// The ring between \`inner\` and \`outer\` radii around the center of \`bounds\`, from \`start\` to
/// \`end\` radians, measured clockwise from 12 o'clock. \`None\` when there is nothing to fill.
fn arc_path(bounds: Bounds<Pixels>, inner: f32, outer: f32, start: f32, end: f32) -> Option<Path> {
    const EPSILON: f32 = 1e-12;
    // Screen angles run clockwise from 3 o'clock.
    let start = start - PI / 2.;
    let end = end - PI / 2.;
    let sweep = end - start;
    // A full circle is drawn a hair short, or its two ends would be one point.
    let pad = if sweep >= PI { 0.0001 } else { 0. };
    let r0 = inner.max(0.);
    let r1 = outer.max(0.);
    let center_x = bounds.origin.x.as_f32() + bounds.size.width.as_f32() / 2.;
    let center_y = bounds.origin.y.as_f32() + bounds.size.height.as_f32() / 2.;
    if r1 < EPSILON || sweep.abs() < EPSILON {
        return None;
    }

    let (a0_outer, a1_outer, a0_inner, a1_inner) = if r0 > EPSILON && pad > 0. {
        let pad_outer = pad;
        let pad_inner = (r1 * pad / r0).min(sweep * 0.8);
        (
            start + pad_outer * 0.5,
            end - pad_outer * 0.5,
            start + pad_inner * 0.5,
            end - pad_inner * 0.5,
        )
    } else {
        (start, end, start, end)
    };
    if a1_outer - a0_outer <= 0. {
        return None;
    }

    let at = |r: f32, angle: f32| {
        point(
            px(center_x + r * angle.cos()),
            px(center_y + r * angle.sin()),
        )
    };
    let mut builder = PathBuilder::fill();
    builder.move_to(at(r1, a0_outer));
    builder.arc_to(
        point(px(r1), px(r1)),
        px(0.),
        (a1_outer - a0_outer).abs() > PI,
        true,
        at(r1, a1_outer),
    );
    if r0 > EPSILON {
        builder.line_to(at(r0, a1_inner));
        builder.arc_to(
            point(px(r0), px(r0)),
            px(0.),
            (a1_inner - a0_inner).abs() > PI,
            false,
            at(r0, a0_inner),
        );
    } else {
        builder.line_to(point(px(center_x), px(center_y)));
    }
    builder.build().ok()
}

/// A canvas filling its parent with the faint ring and, from \`start\` to \`end\` percent, the arc.
fn ring(start: f32, end: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |_, bounds: Bounds<Pixels>, window, _| {
            let stroke = (bounds.size.width * 0.15).min(px(5.)).as_f32();
            let side = bounds.size.width.min(bounds.size.height).as_f32();
            let mid = (side - stroke) / 2.;
            let (inner, outer) = (mid - stroke / 2., mid + stroke / 2.);
            if let Some(path) = arc_path(bounds, inner, outer, 0., TAU) {
                window.paint_path(path, color.opacity(TRACK_OPACITY));
            }
            if end > 0.
                && let Some(path) =
                    arc_path(bounds, inner, outer, start / 100. * TAU, end / 100. * TAU)
            {
                window.paint_path(path, color);
            }
        },
    )
    .absolute()
    .size_full()
}

impl RenderOnce for ProgressCircle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let value = self.value;
        let loading = self.loading;
        let color = self.color.unwrap_or_else(|| theme(cx).accent);
        // The ring cannot sweep more than once around.
        let shown = animated_value(&self.id, value, window, cx).clamp(0., 100.);

        let root = div()
            .id(self.id)
            .role(Role::ProgressIndicator)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(100.)
            .when(!loading, |this| this.aria_numeric_value(f64::from(value)))
            .flex()
            .items_center()
            .justify_center()
            .line_height(relative(1.))
            .map(|this| match self.size {
                Size::XSmall => this.size_2(),
                Size::Small => this.size_3(),
                Size::Medium => this.size_4(),
                Size::Large => this.size_5(),
                Size::Size(s) => this.size(s * 0.75),
            })
            .refine_style(&self.style)
            .children(self.children);

        if loading {
            root.with_animation(
                "progress-circle-loading",
                Animation::new(LOADING_LAP).repeat(),
                move |this, delta| {
                    let end = ease_in_out(delta) * 100.;
                    let start = ease_in_out(((delta - 0.5) / 0.5).clamp(0., 1.)) * 100.;
                    this.child(ring(start, end, color))
                },
            )
            .into_any_element()
        } else {
            root.child(ring(0., shown, color)).into_any_element()
        }
    }
}
