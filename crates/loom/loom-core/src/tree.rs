use std::collections::{BTreeMap, HashMap};
use std::fmt;

use crate::context::Context;
use crate::element::{Element, ElementId, ElementKind, Key};
use crate::event::{Dispatch, Event, EventKind, Handler, Propagation};
use crate::properties::{Properties, PropsPatch};

/// One change a host makes to its copy of the tree, applied in order.
///
/// `Insert` puts a new node at `index` among its parent's children, or makes it the root when
/// it has no parent. `Remove` takes a node and everything under it away. `Move` takes a node
/// out of its parent's children and puts it back at `index` among the rest.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Insert {
        parent: Option<ElementId>,
        index: usize,
        id: ElementId,
        kind: ElementKind,
        props: Properties,
    },
    Remove {
        id: ElementId,
    },
    Move {
        parent: ElementId,
        id: ElementId,
        index: usize,
    },
    Update {
        id: ElementId,
        patch: PropsPatch,
    },
}

/// What one render changed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Commit {
    pub ops: Vec<Op>,
    pub mounted: Vec<ElementId>,
    pub unmounted: Vec<ElementId>,
    pub handlers_changed: Vec<ElementId>,
}

/// A mounted element.
#[derive(Debug, Clone)]
pub struct Node {
    pub(crate) id: ElementId,
    pub(crate) kind: ElementKind,
    pub(crate) key: Option<Key>,
    pub(crate) props: Properties,
    pub(crate) handlers: Vec<(EventKind, Handler)>,
    pub(crate) parent: Option<ElementId>,
    pub(crate) children: Vec<ElementId>,
}

impl Node {
    #[must_use]
    pub fn id(&self) -> ElementId {
        self.id
    }

    #[must_use]
    pub fn kind(&self) -> ElementKind {
        self.kind
    }

    #[must_use]
    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    #[must_use]
    pub fn props(&self) -> &Properties {
        &self.props
    }

    #[must_use]
    pub fn parent(&self) -> Option<ElementId> {
        self.parent
    }

    #[must_use]
    pub fn children(&self) -> &[ElementId] {
        &self.children
    }

    #[must_use]
    pub fn listens(&self, kind: EventKind) -> bool {
        self.handlers.iter().any(|(k, _)| *k == kind)
    }
}

/// The retained tree of mounted elements that renders reconcile against.
#[derive(Debug, Default)]
pub struct Tree {
    pub(crate) nodes: HashMap<ElementId, Node>,
    pub(crate) root: Option<ElementId>,
    next: u64,
}

impl Tree {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn root(&self) -> Option<ElementId> {
        self.root
    }

    #[must_use]
    pub fn node(&self, id: ElementId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    #[must_use]
    pub fn contains(&self, id: ElementId) -> bool {
        self.nodes.contains_key(&id)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Every node, parents before their children, siblings in order.
    #[must_use]
    pub fn walk(&self) -> Vec<ElementId> {
        let mut order = Vec::with_capacity(self.nodes.len());
        let mut pending: Vec<ElementId> = self.root.into_iter().collect();
        while let Some(id) = pending.pop() {
            order.push(id);
            if let Some(node) = self.nodes.get(&id) {
                pending.extend(node.children.iter().rev());
            }
        }
        order
    }

    /// The first node, in walk order, keyed `key`.
    #[must_use]
    pub fn find_by_key(&self, key: &str) -> Option<ElementId> {
        self.walk().into_iter().find(|id| {
            self.nodes
                .get(id)
                .and_then(Node::key)
                .is_some_and(|k| k.as_str() == key)
        })
    }

    /// `id` and its ancestors up to the root.
    #[must_use]
    pub fn ancestry(&self, id: ElementId) -> Vec<ElementId> {
        let mut path = Vec::new();
        let mut current = self.nodes.get(&id);
        while let Some(node) = current {
            path.push(node.id);
            current = node.parent.and_then(|parent| self.nodes.get(&parent));
        }
        path
    }

    /// Sends `event` to `target`'s handlers, then up through its ancestors until one stops it.
    pub fn dispatch(&self, target: ElementId, event: &Event, cx: &mut Context) -> Dispatch {
        let kind = event.kind();
        let mut dispatch = Dispatch::default();
        for id in self.ancestry(target) {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            for (_, handler) in node.handlers.iter().filter(|(k, _)| *k == kind) {
                if dispatch.handled_by.last() != Some(&id) {
                    dispatch.handled_by.push(id);
                }
                if handler.call(event, cx) == Propagation::Stop {
                    dispatch.stopped = true;
                    return dispatch;
                }
            }
        }
        dispatch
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

    pub(crate) fn mount(
        &mut self,
        element: &Element,
        parent: Option<ElementId>,
        index: usize,
        commit: &mut Commit,
    ) -> ElementId {
        self.next += 1;
        let id = ElementId::new(self.next);
        commit.ops.push(Op::Insert {
            parent,
            index,
            id,
            kind: element.kind(),
            props: element.props().clone(),
        });
        commit.mounted.push(id);
        let children = element
            .children()
            .iter()
            .enumerate()
            .map(|(index, child)| self.mount(child, Some(id), index, commit))
            .collect();
        self.nodes.insert(
            id,
            Node {
                id,
                kind: element.kind(),
                key: element.key().cloned(),
                props: element.props().clone(),
                handlers: element.handlers().to_vec(),
                parent,
                children,
            },
        );
        id
    }

    pub(crate) fn unmount(&mut self, id: ElementId, commit: &mut Commit) {
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            if let Some(node) = self.nodes.remove(&id) {
                pending.extend(node.children);
                commit.unmounted.push(id);
            }
        }
    }
}

/// A host-independent picture of a tree: kinds, properties printed as text, and children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub kind: String,
    pub props: BTreeMap<String, String>,
    pub children: Vec<Snapshot>,
}

impl Snapshot {
    fn write(&self, f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
        write!(f, "{:indent$}{}", "", self.kind, indent = depth * 2)?;
        for (name, value) in &self.props {
            write!(f, " {name}={value:?}")?;
        }
        writeln!(f)?;
        self.children
            .iter()
            .try_for_each(|child| child.write(f, depth + 1))
    }
}

impl fmt::Display for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, 0)
    }
}
