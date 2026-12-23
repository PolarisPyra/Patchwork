//! Text with a highlight sweeping across it while something is working.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use std::fmt;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    Hsla, InspectorElementId, IntoElement, LayoutId, LineLayout, ParentElement as _, Pixels, Point,
    RenderOnce, SharedString, StyleRefinement, Styled, StyledText, TextAlign, TextLayout, Window,
    WrapBoundary, div, point, px, size,
};

use crate::StyledExt as _;
use overlay::Slot;

mod overlay;

pub use overlay::{ShimmerCover, ShimmerOverlay};

/// How many nested masks the band is painted through.
///
/// Each layer is narrower and adds a little more of the highlight, so the band fades out
/// softly at its edges. Fewer layers show steps; more cost a glyph paint each per frame.
const LAYERS: usize = 12;

/// The band's half-width as a fraction of the text's width, unless set.
const DEFAULT_SPREAD: f32 = 0.3;

/// The shortest and longest relative half-width: narrower is invisible, wider lights it all.
const MIN_SPREAD: f32 = 0.05;
const MAX_SPREAD: f32 = 1.;

/// How long one sweep takes, unless set.
const DEFAULT_DURATION: Duration = Duration::from_secs(2);

/// How far past each end of the text the band starts and stops, as a fraction of its width,
/// so the text rests unlit for a moment between sweeps.
const SWEEP_MARGIN: f32 = 0.05;

/// The lightness gap below which a highlight would not stand out from the text.
const MIN_LIGHTNESS_GAP: f32 = 0.1;

/// How far the theme-derived highlight moves from the text's color toward the target.
const HIGHLIGHT_MIX: f32 = 0.2;

/// The highlight's strength at the band's center, over a dark and a light theme.
const PEAK_OPACITY_DARK: f32 = 0.6;
const PEAK_OPACITY_LIGHT: f32 = 0.75;

/// The highlight's half-width.
///
/// A relative spread follows the text's width, so short and long labels are lit alike; an
/// absolute one keeps the band the same width on every label.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShimmerSpread {
    /// Half-width as a fraction of the text's width.
    Relative(f32),
    /// Half-width as a fixed length.
    Absolute(Pixels),
}

impl Default for ShimmerSpread {
    fn default() -> Self {
        Self::Relative(DEFAULT_SPREAD)
    }
}

impl From<f32> for ShimmerSpread {
    fn from(fraction: f32) -> Self {
        Self::Relative(fraction)
    }
}

impl From<Pixels> for ShimmerSpread {
    fn from(length: Pixels) -> Self {
        Self::Absolute(length)
    }
}

/// `spread` made usable: a fraction clamped to `0.05..=1.0`, a length of at least one pixel,
/// and `None` for a value that is not finite.
fn clamp_spread(spread: ShimmerSpread) -> Option<ShimmerSpread> {
    match spread {
        ShimmerSpread::Relative(fraction) if fraction.is_finite() => Some(ShimmerSpread::Relative(
            fraction.clamp(MIN_SPREAD, MAX_SPREAD),
        )),
        ShimmerSpread::Absolute(length) if length.as_f32().is_finite() => {
            Some(ShimmerSpread::Absolute(length.max(px(1.))))
        }
        _ => None,
    }
}

/// Text with a smooth loading highlight that follows the theme.
///
/// Font, color, weight, wrapping and truncation come from the parent unless set through
/// [`Styled`]. With reduced motion on, the text stays still and asks for no frames. By
/// default the band's half-width is 30% of the text and one sweep takes two seconds; every
/// shimmer follows the app's shared animation clock.
#[derive(IntoElement)]
pub struct ShimmerText {
    text: SharedString,
    style: StyleRefinement,
    duration: Duration,
    highlight_color: Option<Hsla>,
    spread: ShimmerSpread,
    id: Option<ElementId>,
    on_overlay: bool,
}

impl ShimmerText {
    /// `text` with the default shimmer.
    #[must_use]
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            style: StyleRefinement::default(),
            duration: DEFAULT_DURATION,
            highlight_color: None,
            spread: ShimmerSpread::default(),
            id: None,
            on_overlay: false,
        }
    }

    /// Keys the animation by `id` rather than by the text, so it keeps going as the text
    /// changes and sibling labels with the same text stay apart.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Leaves the highlight to the window's [`ShimmerOverlay`], if it has one, so a sweep does
    /// not redraw the view this text is in. For text the overlay is drawn over: not in a dialog
    /// or a popover.
    #[must_use]
    pub fn on_overlay(mut self) -> Self {
        self.on_overlay = true;
        self
    }

    /// Sets how long one sweep takes; zero is taken as one millisecond.
    #[must_use]
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = duration.max(Duration::from_millis(1));
        self
    }

    /// Draws the highlight in `color` instead of one drawn from the text and theme.
    #[must_use]
    pub fn highlight_color(mut self, color: impl Into<Hsla>) -> Self {
        self.highlight_color = Some(color.into());
        self
    }

    /// Sets the band's half-width: an `f32` is a fraction of the text's width, clamped to
    /// `0.05..=1.0`; [`Pixels`] are a fixed length of at least one pixel. A value that is not
    /// finite leaves the spread as it was.
    #[must_use]
    pub fn spread(mut self, spread: impl Into<ShimmerSpread>) -> Self {
        if let Some(spread) = clamp_spread(spread.into()) {
            self.spread = spread;
        }
        self
    }
}

impl fmt::Debug for ShimmerText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShimmerText")
            .field("text", &self.text)
            .field("duration", &self.duration)
            .field("highlight_color", &self.highlight_color)
            .field("spread", &self.spread)
            .field("id", &self.id)
            .field("on_overlay", &self.on_overlay)
            .finish_non_exhaustive()
    }
}

impl Styled for ShimmerText {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ShimmerText {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.unwrap_or_else(|| self.text.clone().into());
        let container = div().min_w_0().refine_style(&self.style);

        if cx.reduce_motion() {
            return container
                .child(StyledText::new(self.text))
                .into_any_element();
        }

        let theme = quilt_swatch::theme(cx);
        let on_overlay = self.on_overlay && ShimmerOverlay::is_in(window, cx);
        let shimmer = Glyphs {
            text: StyledText::new(self.text),
            overlay: on_overlay.then(|| (id.clone(), self.duration)),
            highlight_color: self.highlight_color,
            background: theme.bg_app,
            foreground: theme.text,
            dark: theme.is_dark(),
            spread: self.spread,
            phase: 0.,
        };
        if on_overlay {
            return container.child(shimmer).into_any_element();
        }
        let shimmer = shimmer.with_animation(id, sweep(self.duration), |mut this, phase| {
            this.phase = phase;
            this
        });

        container.child(shimmer).into_any_element()
    }
}

/// The endless sweep, in step with every other shimmer on the app's clock.
fn sweep(duration: Duration) -> Animation {
    Animation::new(duration).repeat_synced()
}

/// Paints the band over glyphs already laid out by a `StyledText`.
///
/// Leaving the layout to `StyledText` keeps wrapping, truncation, inherited typography and
/// GPUI's glyph cache; nested content masks give a soft band without new text runs per frame.
struct Glyphs {
    text: StyledText,
    /// Set when the window's overlay draws the band: this text's id there, and a sweep's length.
    overlay: Option<(ElementId, Duration)>,
    highlight_color: Option<Hsla>,
    background: Hsla,
    foreground: Hsla,
    dark: bool,
    spread: ShimmerSpread,
    phase: f32,
}

impl Glyphs {
    /// What the band needs to be painted over this text, laid out in `bounds`.
    fn lit(&self, bounds: Bounds<Pixels>, window: &Window) -> Lit {
        let style = window.text_style();
        Lit {
            layout: self.text.layout().clone(),
            bounds,
            color: highlight_color(
                style.color,
                self.background,
                self.foreground,
                self.dark,
                self.highlight_color,
            ),
            text_align: style.text_align,
            spread: self.spread,
        }
    }
}

/// Laid-out text and the look of the band that crosses it.
struct Lit {
    layout: TextLayout,
    bounds: Bounds<Pixels>,
    color: Hsla,
    text_align: TextAlign,
    spread: ShimmerSpread,
}

impl Lit {
    /// Paints the band as it is at `phase` of a sweep, leaving out the glyphs under `covers`.
    fn paint(&self, phase: f32, covers: &[Bounds<Pixels>], window: &mut Window, cx: &mut App) {
        let Self {
            layout,
            bounds,
            color,
            text_align,
            spread,
        } = self;
        let (bounds, color, text_align) = (*bounds, *color, *text_align);
        let masks = std::array::from_fn::<_, LAYERS, _>(|layer| {
            band_bounds(bounds, phase, *spread, layer).map(|bounds| ContentMask { bounds })
        });
        if masks.iter().all(Option::is_none) {
            return;
        }

        let line_height = layout.line_height();
        let mut line_origin = bounds.origin;

        window.paint_layer(|window| {
            for wrapped_line in layout.line_layouts() {
                let line = &wrapped_line.unwrapped_layout;
                let baseline_offset = point(
                    px(0.),
                    (line_height - line.ascent - line.descent) / 2. + line.ascent,
                );
                let mut wraps = wrapped_line.wrap_boundaries.iter().peekable();
                let mut glyph_origin = point(
                    aligned_origin_x(
                        line_origin,
                        bounds.size.width,
                        px(0.),
                        text_align,
                        line,
                        wraps.peek().copied(),
                    ),
                    line_origin.y,
                );
                let mut previous_glyph_position = Point::default();

                for (run_index, run) in line.runs.iter().enumerate() {
                    let glyph_size = cx
                        .text_system()
                        .bounding_box(run.font_id, line.font_size)
                        .size;

                    for (glyph_index, glyph) in run.glyphs.iter().enumerate() {
                        glyph_origin.x += glyph.position.x - previous_glyph_position.x;

                        if wraps.peek().is_some_and(|wrap| {
                            wrap.run_ix == run_index && wrap.glyph_ix == glyph_index
                        }) {
                            wraps.next();
                            glyph_origin.x = aligned_origin_x(
                                line_origin,
                                bounds.size.width,
                                glyph.position.x,
                                text_align,
                                line,
                                wraps.peek().copied(),
                            );
                            glyph_origin.y += line_height;
                        }

                        previous_glyph_position = glyph.position;

                        if glyph.is_emoji {
                            continue;
                        }

                        let glyph_bounds = Bounds::new(glyph_origin, glyph_size);
                        if covers.iter().any(|cover| cover.intersects(&glyph_bounds)) {
                            continue;
                        }
                        let paint_origin =
                            glyph_origin + baseline_offset + point(px(0.), glyph.position.y);

                        for mask in masks.iter().flatten() {
                            if !glyph_bounds.intersects(&mask.bounds) {
                                continue;
                            }
                            window.with_content_mask(Some(*mask), |window| {
                                // A glyph that fails to rasterize is left unlit: the text
                                // under it is already painted.
                                let _ = window.paint_glyph(
                                    paint_origin,
                                    run.font_id,
                                    glyph.id,
                                    line.font_size,
                                    color,
                                );
                            });
                        }
                    }
                }

                line_origin.y += wrapped_line.size(line_height).height;
            }
        });
    }
}

impl Element for Glyphs {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        self.overlay.as_ref().map(|(id, _)| id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.text.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.text
            .prepaint(id, inspector_id, bounds, request_layout, window, cx);
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.text.paint(
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        );
        let lit = self.lit(bounds, window);
        match (id, &self.overlay) {
            (Some(id), Some((_, duration))) => {
                ShimmerOverlay::show(id, Slot::text(lit, *duration, window), window, cx);
            }
            _ => lit.paint(self.phase, &[], window, cx),
        }
    }
}

/// The color each layer of the band paints, so that all of them together reach the peak.
///
/// Without `override_color`, the text's color moved toward the theme's light end in a dark
/// theme and its dark end in a light one, or toward the other end when the text is already
/// there.
fn highlight_color(
    text: Hsla,
    background: Hsla,
    foreground: Hsla,
    dark: bool,
    override_color: Option<Hsla>,
) -> Hsla {
    let highlight = override_color.unwrap_or_else(|| {
        let (target, opposite) = if dark {
            (foreground, background)
        } else {
            (background, foreground)
        };
        let target = if (target.l - text.l).abs() < MIN_LIGHTNESS_GAP {
            opposite
        } else {
            target
        };
        quilt_swatch::mix_oklab(text, target, HIGHLIGHT_MIX)
    });
    let peak: f32 = if dark {
        PEAK_OPACITY_DARK
    } else {
        PEAK_OPACITY_LIGHT
    };
    #[expect(clippy::cast_precision_loss, reason = "LAYERS is a small constant")]
    let layer_opacity = 1. - (1. - peak).powf(1. / LAYERS as f32);
    highlight.opacity(layer_opacity)
}

/// Where `layer` of the band lies over text in `bounds` at `phase` of a sweep, or `None`
/// when it lies outside the text.
fn band_bounds(
    bounds: Bounds<Pixels>,
    phase: f32,
    spread: ShimmerSpread,
    layer: usize,
) -> Option<Bounds<Pixels>> {
    let width = bounds.size.width.as_f32();
    if width <= 0. || bounds.size.height <= px(0.) || layer >= LAYERS {
        return None;
    }

    let half_width = match spread {
        ShimmerSpread::Relative(fraction) => width * fraction,
        ShimmerSpread::Absolute(length) => length.as_f32(),
    };
    let padding = half_width / width + SWEEP_MARGIN;
    let center = phase.mul_add(1. + padding * 2., -padding) * width;
    #[expect(
        clippy::cast_precision_loss,
        reason = "layer is below LAYERS, a small constant"
    )]
    let radius = half_width * (1. - layer as f32 / LAYERS as f32);
    let left = (center - radius).max(0.);
    let right = (center + radius).min(width);

    (right > left).then(|| {
        Bounds::new(
            point(bounds.origin.x + px(left), bounds.origin.y),
            size(px(right - left), bounds.size.height),
        )
    })
}

/// Where a line that starts at `previous_glyph_x` in `layout` starts on screen, under `align`.
fn aligned_origin_x(
    origin: Point<Pixels>,
    align_width: Pixels,
    previous_glyph_x: Pixels,
    align: TextAlign,
    layout: &LineLayout,
    next_wrap: Option<&WrapBoundary>,
) -> Pixels {
    let line_end = next_wrap.map_or(layout.width, |wrap| {
        layout.runs[wrap.run_ix].glyphs[wrap.glyph_ix].position.x
    });
    let line_width = line_end - previous_glyph_x;

    match align {
        TextAlign::Left => origin.x,
        TextAlign::Center => (origin.x * 2. + align_width - line_width) / 2.,
        TextAlign::Right => origin.x + align_width - line_width,
    }
}
