use std::collections::HashMap;

use crate::element::{Element, ElementId, Key};
use crate::event::{EventKind, Handler};
use crate::tree::{Commit, Op, Tree};

fn handler_mask(handlers: &[(EventKind, Handler)]) -> u32 {
    let mut mask = 0u32;
    for (kind, _) in handlers {
        mask |= match kind {
            EventKind::Activate => 1 << 0,
            EventKind::Text => 1 << 1,
            EventKind::Focus => 1 << 2,
            EventKind::Blur => 1 << 3,
            EventKind::Key => 1 << 4,
            EventKind::Scroll => 1 << 5,
            EventKind::PointerDown => 1 << 6,
            EventKind::PointerMove => 1 << 7,
            EventKind::PointerUp => 1 << 8,
            EventKind::Pan => 1 << 9,
            EventKind::Pinch => 1 << 10,
        };
    }
    mask
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Slot<'a> {
    Keyed(&'a Key),
    Unkeyed(usize),
}

/// The positions in `seq` of one of its longest strictly increasing runs.
fn longest_increasing(seq: &[usize]) -> Vec<usize> {
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![None; seq.len()];
    for (i, value) in seq.iter().enumerate() {
        let at = tails.partition_point(|&t| seq[t] < *value);
        if at > 0 {
            previous[i] = Some(tails[at - 1]);
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut run = Vec::with_capacity(tails.len());
    let mut current = tails.last().copied();
    while let Some(i) = current {
        run.push(i);
        current = previous[i];
    }
    run.reverse();
    run
}

impl Tree {
    /// Brings the tree in line with `element` and returns the operations a host needs to follow.
    ///
    /// Elements match their mounted counterparts by key, or by order among their unkeyed siblings,
    /// and keep their identity when the kind matches too. Matched siblings that keep their order
    /// stay put, so a reorder moves as few nodes as it can.
    pub fn render(&mut self, element: &Element) -> Commit {
        let mut commit = Commit::default();
        match self.root {
            Some(root) if self.matches(root, element) => self.patch(root, element, &mut commit),
            old => {
                if let Some(old) = old {
                    self.unmount(old, &mut commit);
                    commit.ops.push(Op::Remove { id: old });
                }
                self.root = Some(self.mount(element, None, 0, &mut commit));
            }
        }
        commit
    }

    fn matches(&self, id: ElementId, element: &Element) -> bool {
        self.nodes
            .get(&id)
            .is_some_and(|node| node.kind == element.kind() && node.key.as_ref() == element.key())
    }

    fn patch(&mut self, id: ElementId, element: &Element, commit: &mut Commit) {
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
        let patch = node.props.diff(element.props());
        let old_mask = handler_mask(&node.handlers);
        let new_mask = handler_mask(element.handlers());
        node.handlers = element.handlers().to_vec();
        if old_mask != new_mask {
            commit.handlers_changed.push(id);
        }
        if !patch.is_empty() {
            node.props.apply(&patch);
            commit.ops.push(Op::Update { id, patch });
        }
        self.reconcile_children(id, element.children(), commit);
    }

    fn reconcile_children(&mut self, parent: ElementId, children: &[Element], commit: &mut Commit) {
        let old_len = self
            .nodes
            .get(&parent)
            .map_or(0, |node| node.children.len());
        if old_len == 0 && children.is_empty() {
            return;
        }
        if old_len == 0 {
            let mut mounted = Vec::with_capacity(children.len());
            for (index, child) in children.iter().enumerate() {
                mounted.push(self.mount(child, Some(parent), index, commit));
            }
            if let Some(node) = self.nodes.get_mut(&parent) {
                node.children = mounted;
            }
            return;
        }
        if children.is_empty() {
            let old = self
                .nodes
                .get_mut(&parent)
                .map(|node| std::mem::take(&mut node.children))
                .unwrap_or_default();
            for id in old {
                self.unmount(id, commit);
                commit.ops.push(Op::Remove { id });
            }
            return;
        }
        if old_len == 1 && children.len() == 1 {
            let old_id = self.nodes[&parent].children[0];
            if self.matches(old_id, &children[0]) {
                self.patch(old_id, &children[0], commit);
                return;
            }
        }
        if old_len == children.len() && children.iter().all(|c| c.key().is_none()) {
            let all_match = self.nodes.get(&parent).is_some_and(|node| {
                node.children
                    .iter()
                    .zip(children)
                    .all(|(&id, child)| self.matches(id, child))
            });
            if all_match {
                let old = self
                    .nodes
                    .get_mut(&parent)
                    .map(|node| std::mem::take(&mut node.children))
                    .unwrap_or_default();
                for (&id, child) in old.iter().zip(children) {
                    self.patch(id, child, commit);
                }
                if let Some(node) = self.nodes.get_mut(&parent) {
                    node.children = old;
                }
                return;
            }
        }

        let old = self
            .nodes
            .get_mut(&parent)
            .map(|node| std::mem::take(&mut node.children))
            .unwrap_or_default();
        let mut used = vec![false; old.len()];
        let mut sources = Vec::with_capacity(children.len());
        let mut in_order = true;
        let mut last_matched: Option<usize> = None;
        {
            let mut by_slot: HashMap<Slot<'_>, usize> = HashMap::with_capacity(old.len());
            let mut old_ordinal = 0usize;
            for (index, id) in old.iter().enumerate() {
                let slot = if let Some(key) = self.nodes.get(id).and_then(|node| node.key.as_ref())
                {
                    Slot::Keyed(key)
                } else {
                    let s = Slot::Unkeyed(old_ordinal);
                    old_ordinal += 1;
                    s
                };
                by_slot.entry(slot).or_insert(index);
            }
            let mut new_ordinal = 0usize;
            for child in children {
                let slot = if let Some(key) = child.key() {
                    Slot::Keyed(key)
                } else {
                    let s = Slot::Unkeyed(new_ordinal);
                    new_ordinal += 1;
                    s
                };
                let matched = by_slot
                    .remove(&slot)
                    .filter(|&index| self.matches(old[index], child));
                if let Some(index) = matched {
                    used[index] = true;
                    if let Some(prev) = last_matched
                        && index < prev
                    {
                        in_order = false;
                    }
                    last_matched = Some(index);
                }
                sources.push(matched);
            }
        }

        for (&id, &was_used) in old.iter().zip(&used) {
            if !was_used {
                self.unmount(id, commit);
                commit.ops.push(Op::Remove { id });
            }
        }

        if in_order {
            let mut next_children = Vec::with_capacity(children.len());
            for (index, (child, source)) in children.iter().zip(sources).enumerate() {
                let id = match source {
                    Some(source) => {
                        let id = old[source];
                        self.patch(id, child, commit);
                        id
                    }
                    None => self.mount(child, Some(parent), index, commit),
                };
                next_children.push(id);
            }
            if let Some(node) = self.nodes.get_mut(&parent) {
                node.children = next_children;
            }
            return;
        }

        let mut current: Vec<ElementId> = old
            .iter()
            .zip(&used)
            .filter_map(|(&id, &was_used)| was_used.then_some(id))
            .collect();

        let matched: Vec<(usize, usize)> = sources
            .iter()
            .enumerate()
            .filter_map(|(new, old)| old.map(|old| (new, old)))
            .collect();
        let order: Vec<usize> = matched.iter().map(|(_, old)| *old).collect();
        let mut stay = vec![false; children.len()];
        for i in longest_increasing(&order) {
            stay[matched[i].0] = true;
        }

        let mut next_placed: Option<ElementId> = None;
        for (i, child) in children.iter().enumerate().rev() {
            let anchor = next_placed;
            let before = |current: &[ElementId]| {
                anchor
                    .and_then(|anchor| current.iter().position(|id| *id == anchor))
                    .unwrap_or(current.len())
            };
            let id = match sources[i] {
                None => {
                    let index = before(&current);
                    let id = self.mount(child, Some(parent), index, commit);
                    current.insert(index, id);
                    id
                }
                Some(source) => {
                    let id = old[source];
                    self.patch(id, child, commit);
                    if !stay[i] {
                        current.retain(|c| *c != id);
                        let index = before(&current);
                        current.insert(index, id);
                        commit.ops.push(Op::Move { parent, id, index });
                    }
                    id
                }
            };
            next_placed = Some(id);
        }
        if let Some(node) = self.nodes.get_mut(&parent) {
            node.children = current;
        }
    }
}
