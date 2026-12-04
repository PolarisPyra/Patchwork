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

#[cfg(test)]
mod tests {
    use loom_core::{Align, Justify, Tree};
    use loom_layout::{Size, solve};

    use super::{LayoutExt, hstack, vstack};
    use crate::view::view;

    #[test]
    fn stacks_lay_out_through_the_solver() {
        let mut tree = Tree::new();
        tree.render(
            &hstack()
                .gap(10.)
                .padding(5.)
                .align(Align::Center)
                .justify(Justify::Start)
                .with_child(view().with_key("a").size(20., 20.))
                .with_child(vstack().with_key("b").grow(1.).height(40.)),
        );
        let layout = solve(&tree, Size::new(200., 100.), &|_: &loom_core::Node, _| {
            Size::ZERO
        });
        let rect = |key: &str| tree.find_by_key(key).and_then(|id| layout.rect(id));
        assert_eq!(rect("a").map(|r| (r.x, r.width)), Some((5., 20.)));
        assert_eq!(
            rect("b").map(|r| (r.x, r.width, r.height)),
            Some((35., 160., 40.))
        );
    }
}
