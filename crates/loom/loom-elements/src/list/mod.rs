mod rows;
mod sticky;

pub use rows::RowHeights;
pub use sticky::sticky_header;

use loom_core::{Element, ElementKind, names};

/// A list showing only the rows in view, with spacers standing in for the rest.
#[must_use]
pub fn list(
    rows: &RowHeights,
    offset: f32,
    viewport: f32,
    overscan: usize,
    render: impl Fn(usize) -> Element,
) -> Element {
    let visible = rows.visible_range(offset, viewport, overscan);
    let spacer = |key: &str, height: f32| {
        Element::new(ElementKind::View)
            .with_key(key)
            .with_prop(names::HEIGHT, height)
    };
    let top = rows.offset_of(visible.start);
    let bottom = rows.total() - rows.offset_of(visible.end);
    Element::new(ElementKind::List)
        .with_child(spacer("spacer-top", top))
        .with_children(visible.map(|i| render(i).with_key(i)))
        .with_child(spacer("spacer-bottom", bottom))
}
