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
