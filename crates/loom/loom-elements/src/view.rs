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
