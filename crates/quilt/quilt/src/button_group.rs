//! A row of related actions with one shared click handler.
use std::rc::Rc;
use gpui::{App, Div, ElementId, Stateful, Window, div, prelude::*};
use crate::{Button, Sizable};

/// Dispatch the position of the pressed button, including repeat clicks.
pub fn button_group(
    id: impl Into<ElementId>,
    buttons: impl IntoIterator<Item = Button>,
    click: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let click = Rc::new(click);
    div()
        .id(id)
        .flex()
        .items_center()
        .children(buttons.into_iter().enumerate().map(|(index, button)| {
            let click = Rc::clone(&click);
            button
                .small()
                .outline()
                .on_click(move |_, window, cx| click(&index, window, cx))
        }))
}
