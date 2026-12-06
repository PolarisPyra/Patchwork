//! The chats put away in the archive. A tap opens one, a long press picks chats to restore or
//! delete together.

// Rust guideline compliant 2026-10-09

use std::collections::HashSet;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::{fs_lg, theme};
use patchwork_mobile::archived::archived;
use patchwork_mobile::shared::time::now_ms;

use crate::screens::chats::actions;
use crate::screens::chats::rows::{chat_row, empty_state, list_item};
use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, icon, icon_button, row, scroll, text, top_bar};

/// What the archive keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The chats picked, while picking.
    picked: Option<HashSet<String>>,
}

/// The ids of the archived chats.
fn archived_ids(cx: &App) -> Vec<String> {
    archived(&Session::get(cx).chats.list)
        .into_iter()
        .map(|chat| chat.id.clone())
        .collect()
}

/// The archived chats picked.
fn picked_ids(shell: &Shell, cx: &App) -> Vec<String> {
    let Some(picked) = &shell.screens.archived.picked else {
        return Vec::new();
    };
    archived_ids(cx)
        .into_iter()
        .filter(|id| picked.contains(id))
        .collect()
}

/// Picks chat `id`, or drops it when picked, starting to pick if not yet.
fn toggle(shell: &mut Shell, id: &str) {
    let picked = shell
        .screens
        .archived
        .picked
        .get_or_insert_with(HashSet::new);
    if !picked.remove(id) {
        picked.insert(id.to_string());
    }
    shell.refresh();
}

/// Stops picking.
fn stop(shell: &mut Shell) {
    shell.screens.archived.picked = None;
    shell.refresh();
}

/// The bar while picking: close, how many are picked, select all, restore and delete.
fn picking_bar(count: usize, all: bool, cx: &App) -> Element {
    let t = theme(cx);
    let (glyph, label) = if all {
        ("check-circle-fill", "Clear selection")
    } else {
        ("circle", "Select all")
    };
    let tint = if all { t.accent } else { t.text };
    row()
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
        .with_child(
            text(format!("{count} selected"))
                .size(fs_lg())
                .bold()
                .fg(t.text)
                .lines(1)
                .grow(1.0),
        )
        .with_child(icon_button(glyph, label, tint, cx, move |shell, cx| {
            shell.screens.archived.picked = Some(if all {
                HashSet::new()
            } else {
                archived_ids(cx).into_iter().collect()
            });
            shell.refresh();
        }))
        .with_child(icon_button(
            "arrow-counter-clockwise",
            "Restore",
            t.text,
            cx,
            |shell, cx| {
                let ids = picked_ids(shell, cx);
                if !ids.is_empty() {
                    actions::restore_many(shell, ids, cx);
                    stop(shell);
                }
            },
        ))
        .with_child(icon_button("trash", "Delete", t.danger, cx, |shell, cx| {
            let ids = picked_ids(shell, cx);
            actions::confirm_delete_many(shell, ids, cx, stop);
        }))
}

pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let session = Session::get(cx);
    let now = now_ms();
    let chats: Vec<_> = archived(&session.chats.list).into_iter().cloned().collect();
    let picked = shell.screens.archived.picked.as_ref();
    let mut list = col();
    if chats.is_empty() && session.projects.loaded {
        list = list.with_child(empty_state(
            "No archived chats. Hold a chat and tap Archive to put it here.",
            t,
        ));
    }
    let count = picked.map_or(0, |picked| {
        chats
            .iter()
            .filter(|chat| picked.contains(&chat.id))
            .count()
    });
    for chat in &chats {
        let id = chat.id.clone();
        let content = chat_row(chat, 0, now, t);
        let item = if let Some(picked) = picked {
            let on = picked.contains(&chat.id);
            let (glyph, tint) = if on {
                ("check-circle-fill", t.accent)
            } else {
                ("circle", t.text_subtle)
            };
            let (tap, hold) = (id.clone(), id);
            list_item(
                format!("chat:{tap}"),
                row()
                    .gap(12.0)
                    .with_child(icon(glyph, 22.0, tint))
                    .with_child(content.grow(1.0)),
                t,
            )
            .tap(move |shell, _| toggle(shell, &tap))
            .long_press(move |shell, _| toggle(shell, &hold))
        } else {
            let (open, hold) = (id.clone(), id.clone());
            list_item(format!("chat:{id}"), content, t)
                .tap(move |shell, cx| shell.open_chat(open.clone(), cx))
                .long_press(move |shell, _| toggle(shell, &hold))
        };
        list = list.with_child(item);
    }
    let bar = if picked.is_some() && !chats.is_empty() {
        picking_bar(count, count == chats.len(), cx)
    } else {
        top_bar(shell, "Archived", Vec::new(), cx)
    };
    col()
        .bg(t.bg_app)
        .with_child(bar)
        .with_child(scroll().with_child(list))
}

pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if shell.screens.archived.picked.is_none() {
        return false;
    }
    stop(shell);
    true
}

pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.archived.picked.is_some()
}

pub(crate) fn shown(shell: &mut Shell, _cx: &mut Cx<'_>) {
    shell.screens.archived.picked = None;
}
