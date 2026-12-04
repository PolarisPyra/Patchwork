use loom_core::{ElementId, ElementKind, EventKind, Node, Tree, names};

/// Whether keyboard focus can land on `node`.
#[must_use]
pub fn is_focusable(node: &Node) -> bool {
    let props = node.props();
    if props.flag(names::HIDDEN) {
        return false;
    }
    match props
        .get(names::TAB_INDEX)
        .and_then(loom_core::PropValue::as_int)
    {
        Some(index) => index >= 0,
        None => {
            node.kind() == ElementKind::Input
                || props.flag(names::FOCUSABLE)
                || node.listens(EventKind::Activate)
        }
    }
}

fn visible(tree: &Tree, id: ElementId) -> bool {
    tree.ancestry(id).iter().all(|id| {
        tree.node(*id)
            .is_some_and(|n| !n.props().flag(names::HIDDEN))
    })
}

/// The order Tab moves focus in: positive tab indexes first, lowest first, then the rest in
/// tree order.
#[must_use]
pub fn focus_order(tree: &Tree) -> Vec<ElementId> {
    let mut ranked: Vec<(i64, usize, ElementId)> = tree
        .walk()
        .into_iter()
        .enumerate()
        .filter_map(|(position, id)| {
            let node = tree.node(id)?;
            if !is_focusable(node) || !visible(tree, id) {
                return None;
            }
            let index = node
                .props()
                .get(names::TAB_INDEX)
                .and_then(loom_core::PropValue::as_int)
                .filter(|index| *index > 0)
                .unwrap_or(i64::MAX);
            Some((index, position, id))
        })
        .collect();
    ranked.sort_unstable();
    ranked.into_iter().map(|(_, _, id)| id).collect()
}

/// Which element has focus, moving forward and back through a focus order and wrapping round.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FocusRing {
    order: Vec<ElementId>,
    current: Option<usize>,
}

impl FocusRing {
    #[must_use]
    pub fn new(order: Vec<ElementId>) -> Self {
        Self {
            order,
            current: None,
        }
    }

    /// Takes a new order, keeping focus on the same element if it is still in it.
    pub fn sync(&mut self, order: Vec<ElementId>) {
        let focused = self.current();
        self.order = order;
        self.current = focused.and_then(|id| self.order.iter().position(|o| *o == id));
    }

    #[must_use]
    pub fn current(&self) -> Option<ElementId> {
        self.current.and_then(|i| self.order.get(i).copied())
    }

    pub fn forward(&mut self) -> Option<ElementId> {
        if self.order.is_empty() {
            return None;
        }
        self.current = Some(self.current.map_or(0, |i| (i + 1) % self.order.len()));
        self.current()
    }

    pub fn backward(&mut self) -> Option<ElementId> {
        let len = self.order.len();
        if len == 0 {
            return None;
        }
        self.current = Some(self.current.map_or(len - 1, |i| (i + len - 1) % len));
        self.current()
    }

    /// Focuses `id`, returning whether it is in the order.
    pub fn focus(&mut self, id: ElementId) -> bool {
        self.current = self.order.iter().position(|o| *o == id);
        self.current.is_some()
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementKind, ElementId, Tree, names};

    use super::{FocusRing, focus_order};

    fn input(key: &str) -> Element {
        Element::new(ElementKind::Input).with_key(key)
    }

    #[test]
    fn positive_tab_indexes_go_first_and_hidden_ones_drop_out() {
        let mut tree = Tree::new();
        tree.render(
            &Element::new(ElementKind::Stack)
                .with_child(input("a"))
                .with_child(input("b").with_prop(names::TAB_INDEX, 2))
                .with_child(input("c").with_prop(names::TAB_INDEX, 1))
                .with_child(input("skip").with_prop(names::TAB_INDEX, -1))
                .with_child(
                    Element::new(ElementKind::View)
                        .with_prop(names::HIDDEN, true)
                        .with_child(input("hidden")),
                )
                .with_child(
                    Element::new(ElementKind::View)
                        .with_key("d")
                        .with_prop(names::FOCUSABLE, true),
                ),
        );
        let keys: Vec<_> = focus_order(&tree)
            .into_iter()
            .filter_map(|id| tree.node(id)?.key().map(|k| k.as_str().to_owned()))
            .collect();
        assert_eq!(keys, ["c", "b", "a", "d"]);
    }

    #[test]
    fn the_ring_wraps_both_ways_and_survives_a_new_order() {
        let ids: Vec<_> = (1..=3).map(ElementId::new).collect();
        let mut ring = FocusRing::new(ids.clone());
        assert_eq!(ring.backward(), Some(ids[2]));
        assert_eq!(ring.forward(), Some(ids[0]));
        assert!(ring.focus(ids[1]));
        ring.sync(vec![ids[1], ids[2]]);
        assert_eq!(ring.current(), Some(ids[1]));
        ring.sync(vec![ids[2]]);
        assert_eq!(ring.current(), None);
        assert!(!ring.focus(ids[0]));
        assert_eq!(FocusRing::default().forward(), None);
    }
}
