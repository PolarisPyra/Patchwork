use loom_core::{Element, ElementKind, EventKind, Propagation, names};

use crate::text::text;

#[must_use]
pub fn view() -> Element {
    Element::new(ElementKind::View)
}

/// A pressable view labelled `label` that runs `on_press` when activated.
#[must_use]
pub fn button(label: &str, on_press: impl Fn(&mut loom_core::Context) + 'static) -> Element {
    view()
        .with_prop(names::ROLE, "button")
        .with_prop(names::LABEL, label)
        .with_prop(names::FOCUSABLE, true)
        .on(EventKind::Activate, move |_, cx| {
            on_press(cx);
            Propagation::Stop
        })
        .with_child(text(label))
}

#[cfg(test)]
mod tests {
    use loom_core::{Context, Event, EventKind, Tree, names};

    use super::button;

    #[test]
    fn a_button_runs_its_action_and_stops_the_event() {
        let mut tree = Tree::new();
        tree.render(&button("Save", |cx| cx.set("saved", true)));
        let Some(root) = tree.root() else {
            panic!("nothing mounted");
        };
        let mut cx = Context::default();
        let dispatch = tree.dispatch(root, &Event::Activate, &mut cx);
        assert!(dispatch.stopped);
        assert_eq!(cx.get::<bool>("saved"), Some(&true));
        let node = tree.node(root);
        assert!(node.is_some_and(|n| n.listens(EventKind::Activate)));
        assert_eq!(
            node.and_then(|n| n.props().text(names::LABEL)),
            Some("Save")
        );
    }
}
