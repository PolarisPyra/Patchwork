//! The guest's copy of the Loom tree, and the frames that bring Java's views in line with it.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

use loom_core::{Context, Element, ElementId, Event, EventKind, Op, PropValue, PropsPatch, Tree};

const LISTEN: &str = "listen";

const LISTENS: [(EventKind, i64); 6] = [
    (EventKind::Activate, 1),
    (EventKind::Text, 2),
    (EventKind::Focus, 4),
    (EventKind::Blur, 4),
    (EventKind::Key, 8),
    (EventKind::Scroll, 16),
];

/// A Loom tree whose changes go to Java as frames.
///
/// Each view hears only the events its element has handlers for: the surface tells Java through
/// a `listen` property, a mask of 1 for taps, 2 for text, 4 for focus, 8 for keys and 16 for
/// scrolling.
#[derive(Debug, Default)]
pub struct Surface {
    tree: Tree,
    cx: Context,
    masks: HashMap<ElementId, i64>,
}

impl Surface {
    /// An empty surface.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Brings the tree in line with `root`, returning the frame for Java, or None when nothing
    /// changed.
    pub fn render(&mut self, root: &Element) -> Option<Vec<u8>> {
        let commit = self.tree.render(root);
        for id in &commit.unmounted {
            self.masks.remove(id);
        }
        let mut ops = commit.ops;
        for op in &mut ops {
            if let Op::Insert { id, props, .. } = op {
                let mask = self.mask(*id);
                if mask != 0 {
                    props.set(LISTEN, mask);
                }
                self.masks.insert(*id, mask);
            }
        }
        for id in self.tree.walk() {
            let mask = self.mask(id);
            if self.masks.insert(id, mask).is_some_and(|old| old != mask) {
                ops.push(Op::Update {
                    id,
                    patch: PropsPatch {
                        set: vec![(LISTEN.to_owned(), PropValue::Int(mask))],
                        removed: Vec::new(),
                    },
                });
            }
        }
        let tree = &self.tree;
        self.cx.prune(|id| tree.contains(id));
        (!ops.is_empty()).then(|| crate::frame::encode_frame(&ops))
    }

    /// Forgets what Java has, so the next render sends the whole tree again.
    pub fn reset(&mut self) {
        self.tree = Tree::new();
        self.masks.clear();
    }

    /// Sends `event` to the element Java knows as `id`, and up through its ancestors.
    /// Returns whether any handler ran.
    pub fn dispatch(&mut self, id: u64, event: &Event) -> bool {
        let id = ElementId::new(id);
        if !self.tree.contains(id) {
            return false;
        }
        match event {
            Event::Focus => self.cx.focus(Some(id)),
            Event::Blur if self.cx.focused() == Some(id) => self.cx.focus(None),
            _ => {}
        }
        self.tree.dispatch(id, event, &mut self.cx).handled()
    }

    /// The state handlers read and write.
    pub fn context(&mut self) -> &mut Context {
        &mut self.cx
    }

    fn mask(&self, id: ElementId) -> i64 {
        self.tree.node(id).map_or(0, |node| {
            LISTENS
                .iter()
                .filter(|(kind, _)| node.listens(*kind))
                .fold(0, |mask, (_, bit)| mask | bit)
        })
    }
}

#[cfg(test)]
mod tests {
    use loom_core::{ElementKind, Propagation};

    use super::*;

    fn button(label: &str, tappable: bool) -> Element {
        let text = Element::new(ElementKind::Text).with_prop("text", label);
        let view = Element::new(ElementKind::View).with_child(text);
        if tappable {
            view.on(EventKind::Activate, |_, cx| {
                cx.update("taps", || 0_u32, |n| *n += 1);
                Propagation::Stop
            })
        } else {
            view
        }
    }

    fn ops(frame: &[u8]) -> Vec<Op> {
        crate::frame::decode_frame(frame).unwrap_or_default()
    }

    #[test]
    fn first_render_inserts_with_listen_mask() {
        let mut surface = Surface::new();
        let frame = surface.render(&button("Go", true)).unwrap_or_default();
        let ops = ops(&frame);
        assert_eq!(ops.len(), 2);
        let Op::Insert { props, parent, .. } = &ops[0] else {
            panic!("expected an insert");
        };
        assert_eq!(*parent, None);
        assert_eq!(props.get(LISTEN), Some(&PropValue::Int(1)));
        let Op::Insert { props, .. } = &ops[1] else {
            panic!("expected an insert");
        };
        assert_eq!(props.get(LISTEN), None);
    }

    #[test]
    fn unchanged_render_sends_nothing() {
        let mut surface = Surface::new();
        surface.render(&button("Go", true));
        assert_eq!(surface.render(&button("Go", true)), None);
    }

    #[test]
    fn gaining_a_handler_updates_the_mask() {
        let mut surface = Surface::new();
        surface.render(&button("Go", false));
        let frame = surface.render(&button("Go", true)).unwrap_or_default();
        let ops = ops(&frame);
        assert_eq!(ops.len(), 1);
        let Op::Update { patch, .. } = &ops[0] else {
            panic!("expected an update");
        };
        assert_eq!(patch.set, vec![(LISTEN.to_owned(), PropValue::Int(1))]);
    }

    #[test]
    fn dispatch_bubbles_to_the_tappable_parent() {
        let mut surface = Surface::new();
        let frame = surface.render(&button("Go", true)).unwrap_or_default();
        let Some(Op::Insert { id: text, .. }) = ops(&frame).into_iter().nth(1) else {
            panic!("expected the text's insert");
        };
        assert!(surface.dispatch(text.get(), &Event::Activate));
        assert_eq!(surface.context().get::<u32>("taps"), Some(&1));
        assert!(!surface.dispatch(9999, &Event::Activate));
    }

    #[test]
    fn reset_sends_everything_again() {
        let mut surface = Surface::new();
        surface.render(&button("Go", true));
        surface.reset();
        let frame = surface.render(&button("Go", true)).unwrap_or_default();
        assert_eq!(ops(&frame).len(), 2);
    }
}
