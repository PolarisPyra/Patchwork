use std::rc::Rc;

use gpui::component::Sizable as _;
use gpui::component::WindowExt as _;
use gpui::component::notification::Notification;
use gpui::{App, ElementId, SharedString, Window};

/// A passing toast saying `message`, with an Undo button that runs `undo` and closes it.
///
/// `K` marks the toast, so a newer one of the same kind replaces it.
pub fn undo_toast<K: 'static>(
    message: impl Into<SharedString>,
    id: impl Into<ElementId>,
    undo: impl Fn(&mut Window, &mut App) + 'static,
) -> Notification {
    let id = id.into();
    let undo = Rc::new(undo);
    Notification::new()
        .id::<K>()
        .message(message)
        .action(move |_, _, _| {
            let undo = Rc::clone(&undo);
            crate::button(id.clone())
                .small()
                .label("Undo")
                .on_click(move |_, window, cx| {
                    undo(window, cx);
                    window.remove_notification::<K>(cx);
                })
        })
        .autohide(true)
}
