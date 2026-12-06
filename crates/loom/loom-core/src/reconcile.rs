use std::collections::{HashMap, HashSet};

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
        };
    }
    mask
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Slot {
    Keyed(Key),
    Unkeyed(usize),
}

fn slots<'a>(keys: impl Iterator<Item = Option<&'a Key>>) -> Vec<Slot> {
    let mut ordinal = 0;
    keys.map(|key| {
        if let Some(key) = key {
            Slot::Keyed(key.clone())
        } else {
            ordinal += 1;
            Slot::Unkeyed(ordinal - 1)
        }
    })
    .collect()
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
        let old: Vec<ElementId> = self
            .nodes
            .get(&parent)
            .map(|node| node.children.clone())
            .unwrap_or_default();
        let old_slots = slots(
            old.iter()
                .map(|id| self.nodes.get(id).and_then(|node| node.key.as_ref())),
        );
        let mut by_slot: HashMap<Slot, usize> = HashMap::new();
        for (index, slot) in old_slots.into_iter().enumerate() {
            by_slot.entry(slot).or_insert(index);
        }
        let mut used = vec![false; old.len()];
        let sources: Vec<Option<usize>> = slots(children.iter().map(Element::key))
            .into_iter()
            .zip(children)
            .map(|(slot, child)| {
                let index = by_slot.remove(&slot)?;
                self.matches(old[index], child).then(|| {
                    used[index] = true;
                    index
                })
            })
            .collect();

        for (index, id) in old.iter().enumerate() {
            if !used[index] {
                self.unmount(*id, commit);
                commit.ops.push(Op::Remove { id: *id });
            }
        }
        let mut current: Vec<ElementId> = old
            .iter()
            .zip(&used)
            .filter_map(|(id, used)| used.then_some(*id))
            .collect();

        let matched: Vec<(usize, usize)> = sources
            .iter()
            .enumerate()
            .filter_map(|(new, old)| old.map(|old| (new, old)))
            .collect();
        let order: Vec<usize> = matched.iter().map(|(_, old)| *old).collect();
        let stay: HashSet<usize> = longest_increasing(&order)
            .into_iter()
            .map(|i| matched[i].0)
            .collect();

        let mut placed: Vec<Option<ElementId>> = vec![None; children.len()];
        for (i, child) in children.iter().enumerate().rev() {
            let anchor = placed.get(i + 1).copied().flatten();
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
                    if !stay.contains(&i) {
                        current.retain(|c| *c != id);
                        let index = before(&current);
                        current.insert(index, id);
                        commit.ops.push(Op::Move { parent, id, index });
                    }
                    id
                }
            };
            placed[i] = Some(id);
        }
        if let Some(node) = self.nodes.get_mut(&parent) {
            node.children = current;
        }
    }
}
