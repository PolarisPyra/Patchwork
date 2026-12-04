use gpui::component::switch::Switch;
use gpui::{ElementId, SharedString, prelude::*};

use crate::Theme;

pub fn switch(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on: bool,
    t: &Theme,
) -> Switch {
    Switch::new(ElementId::Name(id.into()))
        .cursor_pointer()
        .checked(on)
        .accessibility_label(label.into())
        .color(t.accent)
        .flex_none()
}
