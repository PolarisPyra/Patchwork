//! The projects on the Patchwork, each with its newest chat.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::{fs_sm, theme};
use patchwork_mobile::projects::project_rows;
use patchwork_mobile::shared::count;
use patchwork_mobile::shared::time::{ago_ms, now_ms};

use crate::screens::chats::{self, actions, rows};
use crate::shell::{Screen, Shell};
use crate::ui::{
    Cx, Ui as _, col, compat_banner, icon, icon_button, row, scroll, spacer, text, top_bar,
};

/// What the screen keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The projects picked, while picking.
    picked: Option<HashSet<String>>,
}

/// The projects picked that are still there.
fn picked_ids(shell: &Shell, cx: &App) -> Vec<String> {
    let Some(picked) = &shell.screens.projects.picked else {
        return Vec::new();
    };
    Session::get(cx)
        .projects
        .list
        .iter()
        .filter(|project| picked.contains(&project.id))
        .map(|project| project.id.clone())
        .collect()
}

/// Picks project `id`, or drops it when picked, starting to pick if not yet.
fn toggle(shell: &mut Shell, id: &str) {
    let picked = shell
        .screens
        .projects
        .picked
        .get_or_insert_with(HashSet::new);
    if !picked.remove(id) {
        picked.insert(id.to_string());
    }
    shell.refresh();
}

/// Stops picking.
fn stop(shell: &mut Shell) {
    shell.screens.projects.picked = None;
    shell.refresh();
}

/// The bar while picking: close, select all and remove.
fn picking_bar(all: bool, cx: &App) -> Element {
    let t = theme(cx);
    let (glyph, label) = if all {
        ("check-circle-fill", "Clear selection")
    } else {
        ("circle", "Select all")
    };
    let tint = if all { t.accent } else { t.text };
    let bar = row()
        .h(56.0)
        .pad_h(4.0)
        .gap(4.0)
        .with_child(icon_button(
            "x",
            "Stop selecting",
            t.text,
            cx,
            |shell, _| {
                stop(shell);
            },
        ))
        .with_child(spacer());
    bar.with_child(icon_button(glyph, label, tint, cx, move |shell, cx| {
        let ids = if all {
            HashSet::new()
        } else {
            Session::get(cx)
                .projects
                .list
                .iter()
                .map(|project| project.id.clone())
                .collect()
        };
        shell.screens.projects.picked = Some(ids);
        shell.refresh();
    }))
    .with_child(icon_button(
        "minus-circle",
        "Remove",
        t.danger,
        cx,
        |shell, cx| {
            let ids = picked_ids(shell, cx);
            actions::confirm_remove_many(shell, ids, cx, stop);
        },
    ))
}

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
    let picked = shell.screens.projects.picked.as_ref();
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
        let item = match (picked, row.id) {
            (Some(picked), Some(id)) => {
                let (glyph, tint) = if picked.contains(&id) {
                    ("check-circle-fill", t.accent)
                } else {
                    ("circle", t.text_subtle)
                };
                let (tap, hold) = (id.clone(), id);
                rows::list_item(
                    key,
                    crate::ui::row()
                        .gap(12.0)
                        .with_child(icon(glyph, 22.0, tint))
                        .with_child(content.grow(1.0)),
                    t,
                )
                .tap(move |shell, _| toggle(shell, &tap))
                .long_press(move |shell, _| toggle(shell, &hold))
            }
            (Some(_), None) => rows::list_item(key, content, t),
            (None, id) => {
                let open = id.clone();
                let item = rows::list_item(key, content, t).tap(move |shell, cx| {
                    chats::show(shell, open.clone(), cx);
                    shell.open(Screen::Chats, cx);
                });
                match id {
                    Some(id) => item.long_press(move |shell, _| toggle(shell, &id)),
                    None => item,
                }
            }
        };
        list = list.with_child(item);
    }
    let new = icon_button("note-pencil", "New chat", t.text, cx, |shell, cx| {
        shell.new_chat(None, false, cx);
    });
    let count = picked_ids(shell, cx).len();
    let bar = if picked.is_some() && !session.projects.list.is_empty() {
        picking_bar(count == session.projects.list.len(), cx)
    } else {
        top_bar(shell, "Projects", vec![new], cx)
    };
    col()
        .bg(t.bg_app)
        .with_child(bar)
        .with_child(scroll().with_child(list))
}

/// Takes the back gesture to stop picking. Returns whether it did.
pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if shell.screens.projects.picked.is_none() {
        return false;
    }
    stop(shell);
    true
}

/// Whether projects are picked, which the back gesture stops.
pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.projects.picked.is_some()
}

/// The screen just came up.
pub(crate) fn shown(shell: &mut Shell, _cx: &mut Cx<'_>) {
    shell.screens.projects.picked = None;
}
