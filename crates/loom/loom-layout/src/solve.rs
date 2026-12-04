use std::collections::HashMap;

use loom_core::{Align, Axis, ElementId, ElementKind, Justify, Node, Tree, names};

use crate::geometry::{Constraints, Rect, Size, Spacing};

/// Sizes the content of leaves, such as text and images.
pub trait Measure {
    /// How big `node`'s content is when it may take up to `max`.
    fn measure(&self, node: &Node, max: Size) -> Size;
}

impl<F: Fn(&Node, Size) -> Size> Measure for F {
    fn measure(&self, node: &Node, max: Size) -> Size {
        self(node, max)
    }
}

/// Where every node of a tree landed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    rects: HashMap<ElementId, Rect>,
}

impl Layout {
    #[must_use]
    pub fn rect(&self, id: ElementId) -> Option<Rect> {
        self.rects.get(&id).copied()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.rects.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// The deepest node whose box holds the point, as a pointer would hit it.
    #[must_use]
    pub fn hit(&self, tree: &Tree, x: f32, y: f32) -> Option<ElementId> {
        tree.walk()
            .into_iter()
            .rev()
            .find(|id| self.rect(*id).is_some_and(|r| r.contains(x, y)))
    }
}

/// Lays `tree` out in a viewport of `viewport`, the root filling it.
///
/// Containers read `axis`, `gap`, `padding`, `align`, `justify`, `width`, `height` and
/// `grow` from their properties. Children of a horizontal or vertical container line up along
/// its axis, a depth container stacks them, and a flow wraps them into rows. Leaves take the size
/// `measure` gives them, and hidden nodes take no room.
pub fn solve(tree: &Tree, viewport: Size, measure: &impl Measure) -> Layout {
    let mut solver = Solver {
        tree,
        measure,
        sizes: HashMap::new(),
        offsets: HashMap::new(),
    };
    let mut layout = Layout::default();
    if let Some(root) = tree.root() {
        solver.layout(root, Constraints::tight(viewport));
        solver.offsets.insert(root, (0., 0.));
        solver.place(root, (0., 0.), &mut layout);
    }
    layout
}

struct Solver<'a, M> {
    tree: &'a Tree,
    measure: &'a M,
    sizes: HashMap<ElementId, Size>,
    offsets: HashMap<ElementId, (f32, f32)>,
}

fn main_of(axis: Axis, size: Size) -> f32 {
    if axis == Axis::Horizontal {
        size.width
    } else {
        size.height
    }
}

fn cross_of(axis: Axis, size: Size) -> f32 {
    if axis == Axis::Horizontal {
        size.height
    } else {
        size.width
    }
}

fn from_axes(axis: Axis, main: f32, cross: f32) -> Size {
    if axis == Axis::Horizontal {
        Size::new(main, cross)
    } else {
        Size::new(cross, main)
    }
}

fn aligned(align: Align, room: f32, size: f32) -> f32 {
    match align {
        Align::Start | Align::Stretch => 0.,
        Align::Center => ((room - size) / 2.).max(0.),
        Align::End => (room - size).max(0.),
    }
}

impl<M: Measure> Solver<'_, M> {
    fn place(&self, id: ElementId, origin: (f32, f32), layout: &mut Layout) {
        let (dx, dy) = self.offsets.get(&id).copied().unwrap_or_default();
        let size = self.sizes.get(&id).copied().unwrap_or_default();
        let (x, y) = (origin.0 + dx, origin.1 + dy);
        layout
            .rects
            .insert(id, Rect::new(x, y, size.width, size.height));
        if let Some(node) = self.tree.node(id) {
            for child in node.children() {
                self.place(*child, (x, y), layout);
            }
        }
    }

    fn layout(&mut self, id: ElementId, mut c: Constraints) -> Size {
        let Some(node) = self.tree.node(id) else {
            return Size::ZERO;
        };
        let props = node.props();
        if props.flag(names::HIDDEN) {
            self.sizes.insert(id, Size::ZERO);
            return Size::ZERO;
        }
        if let Some(width) = props.float(names::WIDTH) {
            let width = width.clamp(c.min.width, c.max.width.max(c.min.width));
            (c.min.width, c.max.width) = (width, width);
        }
        if let Some(height) = props.float(names::HEIGHT) {
            let height = height.clamp(c.min.height, c.max.height.max(c.min.height));
            (c.min.height, c.max.height) = (height, height);
        }
        let padding = Spacing::uniform(props.float(names::PADDING).unwrap_or(0.).max(0.));
        let inner = c.deflate(padding);
        let content = if node.children().is_empty() {
            self.measure.measure(node, inner.max)
        } else if node.kind() == ElementKind::Flow {
            self.flow(node, inner, padding)
        } else {
            let fallback = if node.kind() == ElementKind::Overlay {
                Axis::Depth
            } else {
                Axis::Vertical
            };
            let axis = props
                .text(names::AXIS)
                .and_then(Axis::parse)
                .unwrap_or(fallback);
            self.stack(node, axis, inner, padding)
        };
        let size = c.constrain(Size::new(
            content.width + padding.horizontal(),
            content.height + padding.vertical(),
        ));
        self.sizes.insert(id, size);
        size
    }

    fn stack(&mut self, node: &Node, axis: Axis, inner: Constraints, padding: Spacing) -> Size {
        let props = node.props();
        let gap = props.float(names::GAP).unwrap_or(0.).max(0.);
        let align = props
            .text(names::ALIGN)
            .and_then(Align::parse)
            .unwrap_or_default();
        let justify = props
            .text(names::JUSTIFY)
            .and_then(Justify::parse)
            .unwrap_or_default();
        let children = node.children();

        if axis == Axis::Depth {
            let stretch = align == Align::Stretch;
            let child_c = if stretch && inner.max.width.is_finite() && inner.max.height.is_finite()
            {
                Constraints::tight(inner.max)
            } else {
                Constraints::loose(inner.max)
            };
            let sizes: Vec<Size> = children
                .iter()
                .map(|child| self.layout(*child, child_c))
                .collect();
            let room = Size::new(
                sizes
                    .iter()
                    .map(|s| s.width)
                    .fold(inner.min.width, f32::max),
                sizes
                    .iter()
                    .map(|s| s.height)
                    .fold(inner.min.height, f32::max),
            );
            for (child, size) in children.iter().zip(&sizes) {
                let x = padding.left + aligned(align, room.width, size.width);
                let y = padding.top + aligned(align, room.height, size.height);
                self.offsets.insert(*child, (x, y));
            }
            return room;
        }

        let max_main = main_of(axis, inner.max);
        let max_cross = cross_of(axis, inner.max);
        let stretch = align == Align::Stretch && max_cross.is_finite();
        let cross_c = |main_min: f32, main_max: f32| {
            let (min_cross, max_cross) = if stretch {
                (max_cross, max_cross)
            } else {
                (0., max_cross)
            };
            Constraints {
                min: from_axes(axis, main_min, min_cross),
                max: from_axes(axis, main_max, max_cross),
            }
        };
        let grows: Vec<f32> = children
            .iter()
            .map(|child| {
                self.tree
                    .node(*child)
                    .and_then(|n| n.props().float(names::GROW))
                    .unwrap_or(0.)
                    .max(0.)
            })
            .collect();
        let mut sizes = vec![Size::ZERO; children.len()];
        for (i, child) in children.iter().enumerate() {
            if grows[i] <= 0. {
                sizes[i] = self.layout(*child, cross_c(0., f32::INFINITY));
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "child counts are small")]
        let gaps = gap * children.len().saturating_sub(1) as f32;
        let used: f32 = sizes.iter().map(|s| main_of(axis, *s)).sum::<f32>() + gaps;
        let total_grow: f32 = grows.iter().sum();
        let remaining = if max_main.is_finite() {
            (max_main - used).max(0.)
        } else {
            0.
        };
        for (i, child) in children.iter().enumerate() {
            if grows[i] > 0. {
                let share = remaining * grows[i] / total_grow;
                sizes[i] = self.layout(*child, cross_c(share, share));
            }
        }

        let content_main: f32 = sizes.iter().map(|s| main_of(axis, *s)).sum::<f32>() + gaps;
        let room_main = content_main.max(main_of(axis, inner.min));
        let room_cross = sizes
            .iter()
            .map(|s| cross_of(axis, *s))
            .fold(cross_of(axis, inner.min), f32::max);
        let free = room_main - content_main;
        #[expect(clippy::cast_precision_loss, reason = "child counts are small")]
        let (mut cursor, spacing) = match justify {
            Justify::SpaceBetween if children.len() > 1 => {
                (0., gap + free / (children.len() - 1) as f32)
            }
            Justify::Start | Justify::SpaceBetween => (0., gap),
            Justify::Center => (free / 2., gap),
            Justify::End => (free, gap),
        };
        for (child, size) in children.iter().zip(&sizes) {
            let cross = aligned(align, room_cross, cross_of(axis, *size));
            let (x, y) = if axis == Axis::Horizontal {
                (cursor, cross)
            } else {
                (cross, cursor)
            };
            self.offsets
                .insert(*child, (padding.left + x, padding.top + y));
            cursor += main_of(axis, *size) + spacing;
        }
        from_axes(axis, room_main, room_cross)
    }

    fn flow(&mut self, node: &Node, inner: Constraints, padding: Spacing) -> Size {
        let gap = node.props().float(names::GAP).unwrap_or(0.).max(0.);
        let limit = inner.max.width;
        let (mut x, mut y, mut line, mut widest) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
        for child in node.children() {
            let size = self.layout(*child, Constraints::loose(inner.max));
            if x > 0. && x + size.width > limit {
                y += line + gap;
                x = 0.;
                line = 0.;
            }
            self.offsets
                .insert(*child, (padding.left + x, padding.top + y));
            widest = widest.max(x + size.width);
            x += size.width + gap;
            line = line.max(size.height);
        }
        Size::new(widest, y + line)
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, Node, Tree, names};

    use super::{Layout, solve};
    use crate::{Rect, Size};

    fn leaf(width: f32, height: f32) -> Element {
        Element::new(ElementKind::View)
            .with_prop(names::WIDTH, width)
            .with_prop(names::HEIGHT, height)
    }

    fn text_measure(node: &Node, max: Size) -> Size {
        let len = node.props().text(names::TEXT).map_or(0, str::len);
        #[expect(clippy::cast_precision_loss, reason = "test strings are short")]
        let width = (len as f32 * 8.).min(max.width);
        Size::new(width, 16.)
    }

    fn lay(root: &Element, viewport: Size) -> (Tree, Layout) {
        let mut tree = Tree::new();
        tree.render(root);
        let layout = solve(&tree, viewport, &text_measure);
        (tree, layout)
    }

    fn rect(tree: &Tree, layout: &Layout, key: &str) -> Rect {
        tree.find_by_key(key)
            .and_then(|id| layout.rect(id))
            .unwrap_or_default()
    }

    #[test]
    fn a_vertical_stack_lines_children_up_with_gap_and_padding() {
        let root = Element::new(ElementKind::Stack)
            .with_prop(names::GAP, 4.)
            .with_prop(names::PADDING, 10.)
            .with_child(leaf(50., 20.).with_key("a"))
            .with_child(leaf(30., 10.).with_key("b"));
        let (tree, layout) = lay(&root, Size::new(200., 300.));
        assert_eq!(rect(&tree, &layout, "a"), Rect::new(10., 10., 50., 20.));
        assert_eq!(rect(&tree, &layout, "b"), Rect::new(10., 34., 30., 10.));
        let root = tree.root().and_then(|id| layout.rect(id));
        assert_eq!(root, Some(Rect::new(0., 0., 200., 300.)));
    }

    #[test]
    fn grow_shares_the_rest_of_a_row() {
        let root = Element::new(ElementKind::Stack)
            .with_prop(names::AXIS, "horizontal")
            .with_prop(names::ALIGN, "stretch")
            .with_child(leaf(40., 10.).with_key("fixed"))
            .with_child(
                Element::new(ElementKind::View)
                    .with_key("one")
                    .with_prop(names::GROW, 1.),
            )
            .with_child(
                Element::new(ElementKind::View)
                    .with_key("three")
                    .with_prop(names::GROW, 3.),
            );
        let (tree, layout) = lay(&root, Size::new(200., 50.));
        assert_eq!(rect(&tree, &layout, "one"), Rect::new(40., 0., 40., 50.));
        assert_eq!(rect(&tree, &layout, "three"), Rect::new(80., 0., 120., 50.));
        assert_eq!(rect(&tree, &layout, "fixed"), Rect::new(0., 0., 40., 50.));
    }

    #[test]
    fn justify_and_align_share_out_spare_room() {
        let root = Element::new(ElementKind::Stack)
            .with_prop(names::AXIS, "horizontal")
            .with_prop(names::JUSTIFY, "space-between")
            .with_prop(names::ALIGN, "center")
            .with_child(leaf(20., 10.).with_key("a"))
            .with_child(leaf(20., 30.).with_key("b"))
            .with_child(leaf(20., 10.).with_key("c"));
        let (tree, layout) = lay(&root, Size::new(100., 40.));
        assert_eq!(rect(&tree, &layout, "a"), Rect::new(0., 15., 20., 10.));
        assert_eq!(rect(&tree, &layout, "b"), Rect::new(40., 5., 20., 30.));
        assert_eq!(rect(&tree, &layout, "c"), Rect::new(80., 15., 20., 10.));
    }

    #[test]
    fn a_flow_wraps_into_rows() {
        let root = Element::new(ElementKind::Stack).with_child(
            Element::new(ElementKind::Flow)
                .with_key("flow")
                .with_prop(names::GAP, 5.)
                .with_children((0..3).map(|i| leaf(40., 10.).with_key(i))),
        );
        let (tree, layout) = lay(&root, Size::new(100., 100.));
        assert_eq!(rect(&tree, &layout, "1"), Rect::new(45., 0., 40., 10.));
        assert_eq!(rect(&tree, &layout, "2"), Rect::new(0., 15., 40., 10.));
        assert_eq!(rect(&tree, &layout, "flow"), Rect::new(0., 0., 85., 25.));
    }

    #[test]
    fn overlays_stack_and_center_their_layers() {
        let root = Element::new(ElementKind::Overlay)
            .with_prop(names::ALIGN, "center")
            .with_child(leaf(100., 100.).with_key("base"))
            .with_child(leaf(20., 10.).with_key("badge"));
        let (tree, layout) = lay(&root, Size::new(100., 100.));
        assert_eq!(rect(&tree, &layout, "badge"), Rect::new(40., 45., 20., 10.));
        assert_eq!(layout.hit(&tree, 50., 50.), tree.find_by_key("badge"));
        assert_eq!(layout.hit(&tree, 5., 5.), tree.find_by_key("base"));
    }

    #[test]
    fn leaves_are_measured_and_hidden_nodes_take_no_room() {
        let root = Element::new(ElementKind::Stack)
            .with_child(
                Element::new(ElementKind::Text)
                    .with_key("t")
                    .with_prop(names::TEXT, "hello"),
            )
            .with_child(
                leaf(10., 10.)
                    .with_key("gone")
                    .with_prop(names::HIDDEN, true),
            )
            .with_child(leaf(500., 10.).with_key("wide"));
        let (tree, layout) = lay(&root, Size::new(100., 100.));
        assert_eq!(rect(&tree, &layout, "t"), Rect::new(0., 0., 40., 16.));
        assert_eq!(rect(&tree, &layout, "gone").height, 0.);
        assert_eq!(rect(&tree, &layout, "wide"), Rect::new(0., 16., 100., 10.));
    }
}
