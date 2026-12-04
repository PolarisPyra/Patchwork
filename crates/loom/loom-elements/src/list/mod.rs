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

#[cfg(test)]
mod tests {
    use loom_core::names;

    use super::{RowHeights, list};
    use crate::text::text;

    #[test]
    fn only_rows_in_view_are_built() {
        let rows = RowHeights::new(vec![20.; 100]);
        let element = list(&rows, 400., 100., 1, |i| text(&i.to_string()));
        let children = element.children();
        assert_eq!(children.len(), 9);
        assert_eq!(children[0].props().float(names::HEIGHT), Some(380.));
        assert_eq!(children[1].key().map(loom_core::Key::as_str), Some("19"));
        assert_eq!(children[8].props().float(names::HEIGHT), Some(1480.));
    }
}
