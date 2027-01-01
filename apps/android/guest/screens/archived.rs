//! The chats and projects put away in the archive. A tap opens a chat or restores a project,
//! and a long press picks rows to restore or remove together.

use crate::shared::prefs::MobilePrefs;
use std::collections::HashSet;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::{fs_sm, theme};
use crate::shared::lists::{archived, archived_projects};
use crate::shared::time::{ago_ms, now_ms};
use crate::shared::{RowStatus, count};

use crate::screens::chats::actions;
use crate::screens::chats::rows::{
    chat_row, empty_state, list_item, list_row, mark, picked_item, placeholder_rows, row_title,
};
use crate::shell::Shell;
use crate::ui::{
    Cx, Ui as _, col, connection_notice, icon_button, picked_haptic, row, scroll, selection_bar,
    text, top_bar,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    Chats,
    Projects,
}

/// What the archive keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// What kind of archived items are currently being picked.
    picking: Option<Pick>,
    /// The chats or projects picked, while picking.
    picked: HashSet<String>,
}

/// The ids of the archived chats or projects for `pick`.
fn archived_ids(pick: Pick, cx: &App) -> Vec<String> {
    let session = Session::get(cx);
    match pick {
        Pick::Chats => archived(&session.chats.list)
            .into_iter()
            .map(|chat| chat.id.clone())
            .collect(),
        Pick::Projects => archived_projects(&session.projects.list)
            .into_iter()
            .map(|project| project.id.clone())
            .collect(),
    }
}

/// The archived items picked that are still archived.
fn picked_ids(shell: &Shell, cx: &App) -> Vec<String> {
    let Some(pick) = shell.screens.archived.picking else {
        return Vec::new();
    };
    archived_ids(pick, cx)
        .into_iter()
        .filter(|id| shell.screens.archived.picked.contains(id))
        .collect()
}

/// Picks `id` under `pick`, or drops it when picked, starting to pick if not yet.
fn toggle(shell: &mut Shell, pick: Pick, id: &str, cx: &App) {
    let state = &mut shell.screens.archived;
    picked_haptic(state.picking == Some(pick), cx);
    if state.picking != Some(pick) {
        state.picking = Some(pick);
        state.picked.clear();
    }
    if !state.picked.remove(id) {
        state.picked.insert(id.to_string());
    }
    shell.refresh();
}

fn toggle_chat(shell: &mut Shell, id: &str, cx: &App) {
    toggle(shell, Pick::Chats, id, cx);
}

fn toggle_project(shell: &mut Shell, id: &str, cx: &App) {
    toggle(shell, Pick::Projects, id, cx);
}

/// Stops picking.
fn stop(shell: &mut Shell) {
    shell.screens.archived.picking = None;
    shell.screens.archived.picked.clear();
    shell.refresh();
}

/// The bar while picking: restore and delete/remove.
fn picking_bar(pick: Pick, all: bool, cx: &App) -> Element {
    let t = theme(cx);
    let actions = match pick {
        Pick::Chats => vec![
            icon_button(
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
            ),
            icon_button("trash", "Delete", t.danger, cx, |shell, cx| {
                let ids = picked_ids(shell, cx);
                actions::confirm_delete_many(shell, ids, cx, stop);
            }),
        ],
        Pick::Projects => vec![
            icon_button(
                "arrow-counter-clockwise",
                "Restore",
                t.text,
                cx,
                |shell, cx| {
                    let ids = picked_ids(shell, cx);
                    if !ids.is_empty() {
                        actions::restore_projects(shell, ids, cx);
                        stop(shell);
                    }
                },
            ),
            icon_button("trash", "Remove", t.danger, cx, |shell, cx| {
                let ids = picked_ids(shell, cx);
                actions::confirm_remove_many(shell, ids, cx, stop);
            }),
        ],
    };
    selection_bar(
        56.0,
        all,
        stop,
        move |shell, all, cx| {
            shell.screens.archived.picked = if all {
                archived_ids(pick, cx).into_iter().collect()
            } else {
                HashSet::new()
            };
        },
        actions,
        cx,
    )
}

fn section_label(key: &str, label: &str, t: &patchwork_ui::Theme) -> Element {
    text(label)
        .with_key(key)
        .size(fs_sm())
        .bold()
        .fg(t.text_subtle)
        .lines(1)
        .pad_h(16.0)
        .pad_top(12.0)
        .pad_bottom(4.0)
}

pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let session = Session::get(cx);
    let now = now_ms();
    let projects: Vec<_> = archived_projects(&session.projects.list)
        .into_iter()
        .cloned()
        .collect();
    let chats: Vec<_> = archived(&session.chats.list).into_iter().cloned().collect();
    let picking = shell.screens.archived.picking;
    let picked = &shell.screens.archived.picked;
    let both = !projects.is_empty() && !chats.is_empty();
    let mut list = col().prop("animate_rows", !MobilePrefs::get(cx).motion_reduced());
    if let Some(notice) = connection_notice(session, cx) {
        list = list.with_child(notice);
    }
    if projects.is_empty() && chats.is_empty() && !session.projects.loaded {
        list = list.with_child(placeholder_rows(t));
    } else if projects.is_empty() && chats.is_empty() {
        list = list.with_child(empty_state(
            "Nothing archived yet. Hold a chat or project and tap Archive to put it here.",
            t,
        ));
    }
    if !projects.is_empty() {
        if both {
            list = list.with_child(section_label("archived-projects-heading", "PROJECTS", t));
        }
        for project in &projects {
            let id = project.id.clone();
            let chat_count = session
                .chats
                .list
                .iter()
                .filter(|c| c.project_id.as_deref() == Some(project.id.as_str()))
                .count();
            let time = project
                .archived_at
                .map_or_else(String::new, |at| ago_ms(at, now));
            let content = list_row(
                mark("folder-simple", t),
                row_title(project.name.clone(), RowStatus::Idle, t.text, true, t),
                time,
                text(count(chat_count, "chat", "chats"))
                    .size(fs_sm())
                    .fg(t.text_muted)
                    .lines(1),
                t,
            );
            let item = if picking == Some(Pick::Projects) {
                picked_item(
                    format!("archived-project:{id}"),
                    &id,
                    picked.contains(&id),
                    content,
                    t,
                    toggle_project,
                )
            } else {
                let restore_row = id.clone();
                let restore_btn = id.clone();
                let hold = id.clone();
                let body = row()
                    .gap(4.0)
                    .with_child(content.grow(1.0))
                    .with_child(icon_button(
                        "arrow-counter-clockwise",
                        &format!("Restore {}", project.name),
                        t.text_muted,
                        cx,
                        move |shell, cx| {
                            actions::restore_projects(shell, vec![restore_btn.clone()], cx);
                        },
                    ));
                list_item(format!("archived-project:{id}"), body, t)
                    .tap(move |shell, cx| {
                        actions::restore_projects(shell, vec![restore_row.clone()], cx);
                    })
                    .long_press(move |shell, cx| toggle_project(shell, &hold, cx))
            };
            list = list.with_child(item);
        }
    }
    if !chats.is_empty() {
        if both {
            list = list.with_child(section_label("archived-chats-heading", "CHATS", t));
        }
        for chat in &chats {
            let id = chat.id.clone();
            let content = chat_row(chat, 0, now, t);
            let item = if picking == Some(Pick::Chats) {
                picked_item(
                    format!("chat:{id}"),
                    &id,
                    picked.contains(&chat.id),
                    content,
                    t,
                    toggle_chat,
                )
            } else {
                let (open, hold) = (id.clone(), id.clone());
                list_item(format!("chat:{id}"), content, t)
                    .tap(move |shell, cx| shell.open_chat(open.clone(), cx))
                    .long_press(move |shell, cx| toggle_chat(shell, &hold, cx))
            };
            list = list.with_child(item);
        }
    }
    let bar = match picking {
        Some(pick) => {
            let total = match pick {
                Pick::Chats => chats.len(),
                Pick::Projects => projects.len(),
            };
            if total > 0 {
                let selected = picked_ids(shell, cx).len();
                picking_bar(pick, selected == total, cx)
            } else {
                top_bar(shell, "Archived", Vec::new(), cx)
            }
        }
        None => top_bar(shell, "Archived", Vec::new(), cx),
    };
    col()
        .bg(t.bg_app)
        .with_child(bar)
        .with_child(scroll().with_child(list))
}

pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if shell.screens.archived.picking.is_none() {
        return false;
    }
    stop(shell);
    true
}

pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.archived.picking.is_some()
}

pub(crate) fn shown(shell: &mut Shell, _cx: &mut Cx<'_>) {
    shell.screens.archived.picking = None;
    shell.screens.archived.picked.clear();
}
