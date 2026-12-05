//! The chats put away in the archive, newest archived first.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::theme;
use patchwork_mobile_drawer::archived::archived;
use patchwork_mobile_shared::time::now_ms;

use crate::screens::chats::actions;
use crate::screens::chats::rows::{chat_row, empty_state, list_item};
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, scroll, top_bar};

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let session = Session::get(cx);
    let now = now_ms();
    let chats: Vec<_> = archived(&session.chats.list).into_iter().cloned().collect();
    let mut list = col();
    if chats.is_empty() && session.projects.loaded {
        list = list.with_child(empty_state(
            "No archived chats. Hold a chat and tap Archive to put it here.",
            t,
        ));
    }
    for chat in chats {
        let id = chat.id.clone();
        list = list.with_child(
            list_item(format!("chat:{id}"), chat_row(&chat, 0, now, t), t)
                .tap(move |shell, cx| shell.open_chat(id.clone(), cx))
                .long_press(move |shell, _| actions::chat_menu(shell, &chat)),
        );
    }
    col()
        .bg(t.bg_app)
        .with_child(top_bar(shell, "Archived", Vec::new(), cx))
        .with_child(scroll().with_child(list))
}

/// Takes the back gesture for something of the screen's own. Returns whether it did.
pub(crate) fn back(_shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    false
}

/// Whether the screen has something of its own the back gesture would close.
pub(crate) fn has_back(_shell: &Shell) -> bool {
    false
}

/// The screen just came up.
pub(crate) fn shown(_shell: &mut Shell, _cx: &mut Cx<'_>) {}
