use std::collections::{HashMap, HashSet};

use crate::element::{Element, ElementId, Key};
use crate::tree::{Commit, Op, Tree};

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
        node.handlers = element.handlers().to_vec();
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

#[cfg(test)]
mod tests {
    use super::longest_increasing;
    use crate::{Context, Element, ElementKind, Event, EventKind, Op, PropValue, Propagation, Tree};

    fn list(keys: &[&str]) -> Element {
        Element::new(ElementKind::List).with_children(keys.iter().map(|key| {
            Element::new(ElementKind::Text)
                .with_key(*key)
                .with_prop("text", *key)
        }))
    }

    fn keys(tree: &Tree) -> Vec<String> {
        let root = tree.root().and_then(|root| tree.node(root));
        root.map(|root| {
            root.children()
                .iter()
                .filter_map(|id| tree.node(*id)?.key().map(|k| k.as_str().to_owned()))
                .collect()
        })
        .unwrap_or_default()
    }

    fn count(ops: &[Op], f: impl Fn(&Op) -> bool) -> usize {
        ops.iter().filter(|op| f(op)).count()
    }

    #[test]
    fn longest_increasing_finds_a_longest_run() {
        assert_eq!(longest_increasing(&[2, 0, 1, 3]), vec![1, 2, 3]);
        assert_eq!(longest_increasing(&[]), Vec::<usize>::new());
        assert_eq!(longest_increasing(&[3, 2, 1]).len(), 1);
    }

    #[test]
    fn the_first_render_inserts_every_node_parent_first() {
        let mut tree = Tree::new();
        let commit = tree.render(&list(&["a", "b"]));
        assert_eq!(commit.ops.len(), 3);
        assert!(matches!(commit.ops[0], Op::Insert { parent: None, .. }));
        assert_eq!(commit.mounted.len(), 3);
        assert_eq!(keys(&tree), ["a", "b"]);
    }

    #[test]
    fn an_unchanged_render_does_nothing() {
        let mut tree = Tree::new();
        tree.render(&list(&["a", "b", "c"]));
        assert_eq!(tree.render(&list(&["a", "b", "c"])).ops, vec![]);
    }

    #[test]
    fn rotating_a_list_moves_a_single_node() {
        let mut tree = Tree::new();
        tree.render(&list(&["a", "b", "c", "d"]));
        let commit = tree.render(&list(&["d", "a", "b", "c"]));
        assert_eq!(commit.ops.len(), 1);
        assert!(matches!(commit.ops[0], Op::Move { index: 0, .. }));
        let commit = tree.render(&list(&["a", "b", "c", "d"]));
        assert_eq!(commit.ops.len(), 1);
        assert!(matches!(commit.ops[0], Op::Move { index: 3, .. }));
        assert_eq!(keys(&tree), ["a", "b", "c", "d"]);
    }

    #[test]
    fn mixed_edits_keep_matched_identities_and_land_in_order() {
        let mut tree = Tree::new();
        tree.render(&list(&["a", "b", "c", "d", "e"]));
        let b = tree.find_by_key("b");
        let commit = tree.render(&list(&["e", "x", "b", "a", "y"]));
        assert_eq!(keys(&tree), ["e", "x", "b", "a", "y"]);
        assert_eq!(tree.find_by_key("b"), b);
        assert_eq!(count(&commit.ops, |op| matches!(op, Op::Remove { .. })), 2);
        assert_eq!(count(&commit.ops, |op| matches!(op, Op::Insert { .. })), 2);
        assert_eq!(count(&commit.ops, |op| matches!(op, Op::Move { .. })), 2);
        assert_eq!(commit.unmounted.len(), 2);
    }

    #[test]
    fn changed_props_become_one_update() {
        let mut tree = Tree::new();
        tree.render(&list(&["a"]));
        let mut next = list(&["a"]);
        next.set_prop("gap", 2);
        let commit = tree.render(&next);
        assert_eq!(commit.ops.len(), 1);
        let Op::Update { patch, .. } = &commit.ops[0] else {
            panic!("expected an update, got {:?}", commit.ops);
        };
        assert_eq!(patch.set, vec![("gap".to_owned(), PropValue::Int(2))]);
    }

    #[test]
    fn a_new_kind_in_the_same_place_replaces_the_node() {
        let mut tree = Tree::new();
        tree.render(&Element::new(ElementKind::View).with_child(Element::new(ElementKind::Text)));
        let commit = tree
            .render(&Element::new(ElementKind::View).with_child(Element::new(ElementKind::Image)));
        assert_eq!(commit.ops.len(), 2);
        assert!(matches!(commit.ops[0], Op::Remove { .. }));
        assert!(matches!(commit.ops[1], Op::Insert { index: 0, .. }));
        let commit = tree.render(&Element::new(ElementKind::Stack));
        assert!(matches!(commit.ops[0], Op::Remove { .. }));
        assert_eq!(tree.len(), 1);
    }

    #[test]
    fn events_bubble_until_a_handler_stops_them() {
        let mut tree = Tree::new();
        let element = Element::new(ElementKind::View)
            .with_key("outer")
            .on(EventKind::Activate, |_, cx| {
                cx.update("outer", || 0, |n: &mut i32| *n += 1);
                Propagation::Continue
            })
            .with_child(
                Element::new(ElementKind::View)
                    .with_key("inner")
                    .on(EventKind::Activate, |_, cx| {
                        cx.update("inner", || 0, |n: &mut i32| *n += 1);
                        Propagation::Continue
                    })
                    .on(EventKind::Key, |_, _| Propagation::Stop),
            );
        tree.render(&element);
        let mut cx = Context::new();
        let inner = tree.find_by_key("inner");
        let Some(inner) = inner else {
            panic!("inner was not mounted");
        };
        let dispatch = tree.dispatch(inner, &Event::Activate, &mut cx);
        assert_eq!(dispatch.handled_by.len(), 2);
        assert!(!dispatch.stopped);
        assert_eq!(cx.get::<i32>("outer"), Some(&1));
        let key = Event::Key {
            key: "a".to_owned(),
            pressed: true,
        };
        let dispatch = tree.dispatch(inner, &key, &mut cx);
        assert!(dispatch.stopped);
        assert!(!tree.dispatch(inner, &Event::Focus, &mut cx).handled());
    }

    #[test]
    fn snapshots_print_kinds_props_and_nesting() {
        let mut tree = Tree::new();
        tree.render(&list(&["a"]));
        let text = tree.snapshot().map(|s| s.to_string()).unwrap_or_default();
        assert_eq!(text, "list\n  text text=\"a\"\n");
    }
}
