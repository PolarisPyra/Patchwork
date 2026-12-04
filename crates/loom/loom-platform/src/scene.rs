use std::collections::HashMap;

use loom_core::{ElementId, ElementKind, Op, Properties, Snapshot};

use crate::host::HostError;

/// A host-side node: what it is, its properties and its children.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneNode {
    pub kind: ElementKind,
    pub props: Properties,
    pub parent: Option<ElementId>,
    pub children: Vec<ElementId>,
}

/// A host's copy of the tree, kept by applying [`Op`]s, for hosts that hold their own.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    nodes: HashMap<ElementId, SceneNode>,
    root: Option<ElementId>,
}

fn invalid(why: impl Into<String>) -> HostError {
    HostError::InvalidOp(why.into())
}

impl Scene {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn root(&self) -> Option<ElementId> {
        self.root
    }

    #[must_use]
    pub fn node(&self, id: ElementId) -> Option<&SceneNode> {
        self.nodes.get(&id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Applies `ops` in order, stopping at the first that does not fit.
    ///
    /// # Errors
    ///
    /// [`HostError::InvalidOp`] for an insert of a node already present or out of range, or a
    /// move, update or removal of a node not present.
    pub fn apply_all(&mut self, ops: &[Op]) -> Result<(), HostError> {
        ops.iter().try_for_each(|op| self.apply(op))
    }

    /// Applies one operation.
    ///
    /// # Errors
    ///
    /// As [`Scene::apply_all`].
    pub fn apply(&mut self, op: &Op) -> Result<(), HostError> {
        match op {
            Op::Insert {
                parent,
                index,
                id,
                kind,
                props,
            } => {
                if self.nodes.contains_key(id) {
                    return Err(invalid(format!("{id} is already present")));
                }
                match parent {
                    None => {
                        if self.root.is_some() {
                            return Err(invalid(format!("{id} would be a second root")));
                        }
                        self.root = Some(*id);
                    }
                    Some(parent) => {
                        let node = self
                            .nodes
                            .get_mut(parent)
                            .ok_or_else(|| invalid(format!("no parent {parent}")))?;
                        if *index > node.children.len() {
                            return Err(invalid(format!("index {index} past the end of {parent}")));
                        }
                        node.children.insert(*index, *id);
                    }
                }
                self.nodes.insert(
                    *id,
                    SceneNode {
                        kind: *kind,
                        props: props.clone(),
                        parent: *parent,
                        children: Vec::new(),
                    },
                );
            }
            Op::Remove { id } => {
                let node = self
                    .nodes
                    .get(id)
                    .ok_or_else(|| invalid(format!("no node {id}")))?;
                match node.parent {
                    Some(parent) => {
                        if let Some(parent) = self.nodes.get_mut(&parent) {
                            parent.children.retain(|child| child != id);
                        }
                    }
                    None => self.root = None,
                }
                let mut pending = vec![*id];
                while let Some(id) = pending.pop() {
                    if let Some(node) = self.nodes.remove(&id) {
                        pending.extend(node.children);
                    }
                }
            }
            Op::Move { parent, id, index } => {
                let node = self
                    .nodes
                    .get_mut(parent)
                    .ok_or_else(|| invalid(format!("no parent {parent}")))?;
                let from = node
                    .children
                    .iter()
                    .position(|child| child == id)
                    .ok_or_else(|| invalid(format!("{id} is not a child of {parent}")))?;
                node.children.remove(from);
                if *index > node.children.len() {
                    return Err(invalid(format!("index {index} past the end of {parent}")));
                }
                node.children.insert(*index, *id);
            }
            Op::Update { id, patch } => {
                let node = self
                    .nodes
                    .get_mut(id)
                    .ok_or_else(|| invalid(format!("no node {id}")))?;
                node.props.apply(patch);
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn snapshot(&self) -> Option<Snapshot> {
        self.root.and_then(|root| self.snapshot_of(root))
    }

    fn snapshot_of(&self, id: ElementId) -> Option<Snapshot> {
        let node = self.nodes.get(&id)?;
        Some(Snapshot {
            kind: node.kind.name().to_owned(),
            props: node
                .props
                .iter()
                .map(|(name, value)| (name.to_owned(), value.to_string()))
                .collect(),
            children: node
                .children
                .iter()
                .filter_map(|child| self.snapshot_of(*child))
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{Element, ElementId, ElementKind, Op, Properties, Tree};

    use super::Scene;
    use crate::HostError;

    fn list(keys: &[&str]) -> Element {
        Element::new(ElementKind::List).with_children(keys.iter().map(|key| {
            Element::new(ElementKind::Text)
                .with_key(*key)
                .with_prop("text", *key)
        }))
    }

    #[test]
    fn a_scene_follows_the_tree_through_every_kind_of_change() {
        let mut tree = Tree::new();
        let mut scene = Scene::new();
        for keys in [
            vec!["a", "b", "c"],
            vec!["c", "a", "d"],
            vec!["d"],
            vec![],
            vec!["e", "d", "c", "b", "a"],
        ] {
            let commit = tree.render(&list(&keys));
            assert_eq!(scene.apply_all(&commit.ops), Ok(()));
            assert_eq!(scene.snapshot(), tree.snapshot());
            assert_eq!(scene.len(), tree.len());
        }
        let commit = tree.render(&Element::new(ElementKind::View));
        assert_eq!(scene.apply_all(&commit.ops), Ok(()));
        assert_eq!(scene.snapshot(), tree.snapshot());
    }

    #[test]
    fn operations_that_do_not_fit_are_turned_down() {
        let mut scene = Scene::new();
        let insert = |id, parent, index| Op::Insert {
            parent,
            index,
            id: ElementId::new(id),
            kind: ElementKind::View,
            props: Properties::new(),
        };
        assert_eq!(scene.apply(&insert(1, None, 0)), Ok(()));
        assert!(matches!(
            scene.apply(&insert(1, None, 0)),
            Err(HostError::InvalidOp(_))
        ));
        assert!(matches!(
            scene.apply(&insert(2, None, 0)),
            Err(HostError::InvalidOp(_))
        ));
        assert!(matches!(
            scene.apply(&insert(2, Some(ElementId::new(1)), 3)),
            Err(HostError::InvalidOp(_))
        ));
        assert!(matches!(
            scene.apply(&Op::Remove {
                id: ElementId::new(9)
            }),
            Err(HostError::InvalidOp(_))
        ));
    }
}
