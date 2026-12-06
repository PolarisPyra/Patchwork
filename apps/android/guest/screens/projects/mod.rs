//! The projects on the Patchwork, each with its newest chat.

// Rust guideline compliant 2026-10-09

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::{fs_sm, theme};
use patchwork_mobile::projects::project_rows;
use patchwork_mobile::shared::count;
use patchwork_mobile::shared::time::{ago_ms, now_ms};

use crate::screens::chats::{self, actions, rows};
use crate::shell::{Screen, Shell};
use crate::ui::{Cx, Ui as _, col, compat_banner, icon_button, scroll, text, top_bar};

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let session = Session::get(cx);
    let now = now_ms();
    let mut list = col();
    if let Some(banner) = compat_banner(cx) {
        list = list.with_child(col().pad_h(16.0).pad_top(8.0).with_child(banner));
    }
    if let Some(notice) = &session.connection.error {
        list = list.with_child(
            text(notice.clone())
                .with_key("notice")
                .size(fs_sm())
                .fg(t.text_muted)
                .pad_h(16.0)
                .pad_v(12.0),
        );
    }
    let listed = project_rows(&session.projects, &session.chats.list);
    if listed.is_empty() && session.projects.loaded {
        list = list.with_child(rows::empty_state(
            "No projects yet. Add a folder in Patchwork on your computer, or tap + to chat.",
            t,
        ));
    }
    for row in listed {
        let live = row.running > 0;
        let time = match (&row.latest, live) {
            (_, true) => "Now".to_string(),
            (Some((_, at)), false) => ago_ms(*at, now),
            (None, false) => String::new(),
        };
        let preview = row.latest.as_ref().map_or_else(
            || count(row.chats, "chat", "chats"),
            |(title, _)| title.clone(),
        );
        let content = rows::list_row(
            rows::mark("folder-simple", t),
            row.name.clone(),
            time,
            text(preview).size(fs_sm()).fg(t.text_muted).lines(1),
            live,
            t,
        );
        let key = format!("project:{}", row.id.as_deref().unwrap_or_default());
        let open = row.id.clone();
        let mut item = rows::list_item(key, content, t).tap(move |shell, cx| {
            chats::show(shell, open.clone(), cx);
            shell.open(Screen::Chats, cx);
        });
        if let Some(id) = row.id {
            let name = row.name;
            item = item.long_press(move |shell, _| {
                let chat_in = id.clone();
                actions::project_menu(shell, id.clone(), &name, move |shell, cx| {
                    shell.new_chat(Some(chat_in.clone()), false, cx);
                });
            });
        }
        list = list.with_child(item);
    }
    let new = icon_button("note-pencil", "New chat", t.text, cx, |shell, cx| {
        shell.new_chat(None, false, cx);
    });
    col()
        .bg(t.bg_app)
        .with_child(top_bar(shell, "Projects", vec![new], cx))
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
