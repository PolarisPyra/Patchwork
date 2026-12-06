use loom_core::{Align, Axis, Element, ElementKind, Justify, names};

fn stack(axis: Axis) -> Element {
    Element::new(ElementKind::Stack).with_prop(names::AXIS, axis)
}

#[must_use]
pub fn vstack() -> Element {
    stack(Axis::Vertical)
}

#[must_use]
pub fn hstack() -> Element {
    stack(Axis::Horizontal)
}

/// Layout properties set by name on any element.
pub trait LayoutExt: Sized {
    #[must_use]
    fn gap(self, gap: f32) -> Self;
    #[must_use]
    fn padding(self, padding: f32) -> Self;
    #[must_use]
    fn width(self, width: f32) -> Self;
    #[must_use]
    fn height(self, height: f32) -> Self;
    #[must_use]
    fn grow(self, grow: f32) -> Self;
    #[must_use]
    fn align(self, align: Align) -> Self;
    #[must_use]
    fn justify(self, justify: Justify) -> Self;
    #[must_use]
    fn hidden(self, hidden: bool) -> Self;
    #[must_use]
    fn size(self, width: f32, height: f32) -> Self {
        self.width(width).height(height)
    }
}

impl LayoutExt for Element {
    fn gap(self, gap: f32) -> Self {
        self.with_prop(names::GAP, gap)
    }

    fn padding(self, padding: f32) -> Self {
        self.with_prop(names::PADDING, padding)
    }

    fn width(self, width: f32) -> Self {
        self.with_prop(names::WIDTH, width)
    }

    fn height(self, height: f32) -> Self {
        self.with_prop(names::HEIGHT, height)
    }

    fn grow(self, grow: f32) -> Self {
        self.with_prop(names::GROW, grow)
    }

    fn align(self, align: Align) -> Self {
        self.with_prop(names::ALIGN, align)
    }

    fn justify(self, justify: Justify) -> Self {
        self.with_prop(names::JUSTIFY, justify)
    }

    fn hidden(self, hidden: bool) -> Self {
        self.with_prop(names::HIDDEN, hidden)
    }
}
