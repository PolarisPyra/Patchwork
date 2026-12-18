use gpui::{Pixels, Point};

mod arc;
mod area;
mod bar;
mod line;
mod pie;
mod radial_line;
mod sankey;
mod stack;

pub use arc::{Arc, ArcData};
pub use area::Area;
pub use bar::{Bar, BarAlignment};
pub use line::Line;
pub use pie::Pie;
pub use radial_line::RadialLine;
pub use sankey::{
    Sankey, SankeyAlign, SankeyError, SankeyGraph, SankeyLink, SankeyLinkLayout, SankeyNodeLayout,
    SankeyValueScale, sankey_link_path,
};
pub use stack::{Stack, StackPoint, StackSeries};

/// The vertices of a step-after curve through `points`, d3's
/// `curveStepAfter`: each step holds the previous value to the next x, then
/// turns to the next value. The last point is included - its turn is the only
/// place the last value is drawn.
pub(crate) fn step_after_vertices(points: &[Point<Pixels>]) -> Vec<Point<Pixels>> {
    let Some((&first, rest)) = points.split_first() else {
        return Vec::new();
    };
    let mut vertices = Vec::with_capacity(points.len() * 2 - 1);
    vertices.push(first);
    let mut previous = first;
    for &point in rest {
        vertices.push(Point::new(point.x, previous.y));
        vertices.push(point);
        previous = point;
    }
    vertices
}
