use std::fmt::Write;

use loom_core::{Element, ElementKind};
use loom_layout::Rect;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Segment {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Close,
}

/// A vector path, kept as SVG path data so every host can draw it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    segments: Vec<Segment>,
}

impl Path {
    #[must_use]
    pub fn move_to(mut self, x: f32, y: f32) -> Self {
        self.segments.push(Segment::Move(x, y));
        self
    }

    #[must_use]
    pub fn line_to(mut self, x: f32, y: f32) -> Self {
        self.segments.push(Segment::Line(x, y));
        self
    }

    #[must_use]
    pub fn quad_to(mut self, cx: f32, cy: f32, x: f32, y: f32) -> Self {
        self.segments.push(Segment::Quad(cx, cy, x, y));
        self
    }

    #[must_use]
    pub fn close(mut self) -> Self {
        self.segments.push(Segment::Close);
        self
    }

    #[must_use]
    pub fn rect(rect: Rect) -> Self {
        Self::default()
            .move_to(rect.x, rect.y)
            .line_to(rect.right(), rect.y)
            .line_to(rect.right(), rect.bottom())
            .line_to(rect.x, rect.bottom())
            .close()
    }

    #[must_use]
    pub fn to_svg(&self) -> String {
        let mut out = String::new();
        for segment in &self.segments {
            if !out.is_empty() {
                out.push(' ');
            }
            let _ = match *segment {
                Segment::Move(x, y) => write!(out, "M{x} {y}"),
                Segment::Line(x, y) => write!(out, "L{x} {y}"),
                Segment::Quad(cx, cy, x, y) => write!(out, "Q{cx} {cy} {x} {y}"),
                Segment::Close => write!(out, "Z"),
            };
        }
        out
    }

    /// The box around every point, control points included.
    #[must_use]
    pub fn bounds(&self) -> Option<Rect> {
        let points = self.segments.iter().flat_map(|s| match *s {
            Segment::Move(x, y) | Segment::Line(x, y) => vec![(x, y)],
            Segment::Quad(cx, cy, x, y) => vec![(cx, cy), (x, y)],
            Segment::Close => Vec::new(),
        });
        points
            .fold(None, |acc: Option<(f32, f32, f32, f32)>, (x, y)| {
                Some(acc.map_or((x, y, x, y), |(l, t, r, b)| {
                    (l.min(x), t.min(y), r.max(x), b.max(y))
                }))
            })
            .map(|(l, t, r, b)| Rect::new(l, t, r - l, b - t))
    }
}

/// A canvas drawing `path`.
#[must_use]
pub fn canvas(path: &Path) -> Element {
    Element::new(ElementKind::Canvas).with_prop("path", path.to_svg())
}

#[cfg(test)]
mod tests {
    use loom_layout::Rect;

    use super::{Path, canvas};

    #[test]
    fn paths_print_as_svg_and_know_their_bounds() {
        let path = Path::default()
            .move_to(1., 2.)
            .quad_to(5., -3., 9., 2.)
            .line_to(4., 8.)
            .close();
        assert_eq!(path.to_svg(), "M1 2 Q5 -3 9 2 L4 8 Z");
        assert_eq!(path.bounds(), Some(Rect::new(1., -3., 8., 11.)));
        assert_eq!(Path::default().bounds(), None);
        let square = Path::rect(Rect::new(0., 0., 2., 2.));
        assert_eq!(
            canvas(&square).props().text("path"),
            Some("M0 0 L2 0 L2 2 L0 2 Z")
        );
    }
}
