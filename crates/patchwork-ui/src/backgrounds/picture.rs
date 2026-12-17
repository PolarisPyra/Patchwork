//! What a backdrop paints at one moment, kept from one frame to the next.
//!
//! A backdrop's picture changes a few times a second, but the window draws itself up to the
//! screen's rate while the pointer moves or a view changes. Working the picture out again on each
//! of those frames, its grids, glows and shaped characters, took a large share of every frame, so
//! a frame whose picture has not changed paints the one it kept.

use gpui::{
    App, BoxShadow, Bounds, Corners, ElementId, FontId, GlyphId, Hsla, PaintQuad, Pixels, Point,
    ShapedLine, TextAlign, Window,
};

/// One thing a picture paints.
enum Mark {
    Quad(Box<PaintQuad>),
    Shadow {
        place: Bounds<Pixels>,
        round: Corners<Pixels>,
        shadow: BoxShadow,
    },
    Glyph {
        at: Point<Pixels>,
        font: FontId,
        glyph: GlyphId,
        size: Pixels,
        color: Hsla,
    },
    Line {
        line: Box<ShapedLine>,
        at: Point<Pixels>,
        height: Pixels,
    },
}

/// The marks of one moment of a backdrop: those painted under everything, then its layers, each
/// over the one before.
///
/// GPUI finds each mark painted on its own a place among everything else in the window, and for
/// a backdrop's thousand characters that took longer than working the picture out. A layer is
/// placed once for all it holds, and draws what it holds by kind: glows, then tiles, then
/// characters.
pub(super) struct Picture {
    layers: Vec<Vec<Mark>>,
}

impl Default for Picture {
    fn default() -> Self {
        Self {
            layers: vec![Vec::new()],
        }
    }
}

impl Picture {
    /// Starts a layer over the marks so far, which the marks after this go in.
    pub(super) fn layer(&mut self) {
        self.layers.push(Vec::new());
    }

    fn mark(&mut self, mark: Mark) {
        if let Some(layer) = self.layers.last_mut() {
            layer.push(mark);
        }
    }

    pub(super) fn quad(&mut self, quad: PaintQuad) {
        self.mark(Mark::Quad(Box::new(quad)));
    }

    pub(super) fn shadow(
        &mut self,
        place: Bounds<Pixels>,
        round: Corners<Pixels>,
        shadow: BoxShadow,
    ) {
        self.mark(Mark::Shadow {
            place,
            round,
            shadow,
        });
    }

    pub(super) fn glyph(
        &mut self,
        at: Point<Pixels>,
        font: FontId,
        glyph: GlyphId,
        size: Pixels,
        color: Hsla,
    ) {
        self.mark(Mark::Glyph {
            at,
            font,
            glyph,
            size,
            color,
        });
    }

    /// A shaped line, for a character outside ASCII that may fall back to another font.
    pub(super) fn line(&mut self, line: ShapedLine, at: Point<Pixels>, height: Pixels) {
        self.mark(Mark::Line {
            line: Box::new(line),
            at,
            height,
        });
    }

    fn paint(&self, window: &mut Window, cx: &mut App) {
        let mut layers = self.layers.iter();
        if let Some(under) = layers.next() {
            paint_marks(under, window, cx);
        }
        for layer in layers {
            window.paint_layer(|window| paint_marks(layer, window, cx));
        }
    }
}

fn paint_marks(marks: &[Mark], window: &mut Window, cx: &mut App) {
    for mark in marks {
        match mark {
            Mark::Quad(quad) => window.paint_quad(PaintQuad::clone(quad)),
            Mark::Shadow {
                place,
                round,
                shadow,
            } => window.paint_drop_shadows(*place, *round, std::slice::from_ref(shadow)),
            Mark::Glyph {
                at,
                font,
                glyph,
                size,
                color,
            } => {
                if let Err(e) = window.paint_glyph(*at, *font, *glyph, *size, *color) {
                    log::debug!(error:% = e; "could not paint a background glyph: {{error}}");
                }
            }
            Mark::Line { line, at, height } => {
                if let Err(e) = line.paint(*at, *height, TextAlign::Left, None, window, cx) {
                    log::debug!(error:% = e; "could not paint a background character: {{error}}");
                }
            }
        }
    }
}

/// Paints the picture of the element being painted. `moment` names what it shows: its time,
/// place and anything else it is drawn from, and `draw` works it out only when `moment`
/// differs from the one the last frame painted.
pub(super) fn paint_kept<K: PartialEq + 'static>(
    moment: K,
    window: &mut Window,
    cx: &mut App,
    draw: impl FnOnce(&mut Picture, &mut Window, &mut App),
) {
    window.with_global_id(ElementId::Name("backdrop-picture".into()), |id, window| {
        window.with_element_state(id, |kept: Option<(K, Picture)>, window| {
            let kept = match kept {
                Some((shown, picture)) if shown == moment => (shown, picture),
                _ => {
                    let mut picture = Picture::default();
                    draw(&mut picture, window, cx);
                    (moment, picture)
                }
            };
            kept.1.paint(window, cx);
            ((), kept)
        });
    });
}
