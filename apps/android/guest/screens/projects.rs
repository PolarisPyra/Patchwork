//! The projects on the Patchwork, each with its newest chat.

use std::collections::{HashMap, HashSet};

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::{fs_sm, theme};
use crate::shared::lists::project_rows;
use crate::shared::time::{ago_ms, now_ms};
use crate::shared::{CHECK, RowStatus, TOUCH, count};
use patchwork_protocol::chats::Chat;

use crate::screens::chats::{self, actions, rows};
use crate::shell::{Screen, Shell};
use crate::ui::{
    Cx, Ui as _, col, compat_banner, connection_banner, icon, icon_button, picked_haptic, scroll,
    selection_bar, text, top_bar,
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
fn toggle(shell: &mut Shell, id: &str, cx: &App) {
    picked_haptic(shell.screens.projects.picked.is_some(), cx);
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

/// The bar while picking: remove.
fn picking_bar(all: bool, cx: &App) -> Element {
    let t = theme(cx);
    selection_bar(
        56.0,
        all,
        stop,
        |shell, all, cx| {
            let ids = if all {
                Session::get(cx)
                    .projects
                    .list
                    .iter()
                    .map(|project| project.id.clone())
                    .collect()
            } else {
                HashSet::new()
            };
            shell.screens.projects.picked = Some(ids);
        },
        vec![icon_button("trash", "Remove", t.danger, cx, |shell, cx| {
            let ids = picked_ids(shell, cx);
            actions::confirm_remove_many(shell, ids, cx, stop);
        })],
        cx,
    )
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let session = Session::get(cx);
    let now = now_ms();
    let mut list = col().prop("animate_rows", true);
    if let Some(banner) = compat_banner(cx) {
        list = list.with_child(col().pad_h(16.0).pad_top(8.0).with_child(banner));
    }
    if let Some(notice) = session
        .connection
        .error
        .as_ref()
        .filter(|notice| !notice.trim().is_empty())
    {
        list = list.with_child(
            col()
                .pad_h(16.0)
                .pad_top(8.0)
                .with_child(connection_banner(notice.clone(), cx)),
        );
    }
    let picked = shell.screens.projects.picked.as_ref();
    let listed = project_rows(&session.projects, &session.chats.list);
    let pending = rows::approval_counts(&session.approvals.list);
    let by_id: HashMap<&str, &Chat> = session
        .chats
        .list
        .iter()
        .map(|chat| (chat.id.as_str(), chat))
        .collect();
    if listed.is_empty() && !session.projects.loaded {
        list = list.with_child(rows::placeholder_rows(t));
    } else if listed.is_empty() {
        list = list.with_child(rows::empty_state(
            "No projects yet. Add a folder in Patchwork on your computer, or tap the pencil to start a chat.",
            t,
        ));
    }
    for row in listed {
        let status = RowStatus::highest(row.ids.iter().filter_map(|id| {
            by_id.get(id.as_str()).map(|chat| {
                let waiting = pending.get(id).copied().unwrap_or(0);
                RowStatus::of(chat, waiting, false)
            })
        }));
        let time = row
            .latest
            .as_ref()
            .map_or_else(String::new, |(_, at)| ago_ms(*at, now));
        let preview = row.latest.as_ref().map_or_else(
            || count(row.chats, "chat", "chats"),
            |(title, _)| title.clone(),
        );
        let content = rows::list_row(
            rows::mark("folder-simple", t),
            rows::row_title(row.name.clone(), status, t.text, true, t),
            time,
            text(preview).size(fs_sm()).fg(t.text_muted).lines(1),
            t,
        );
        let key = format!("project:{}", row.id.as_deref().unwrap_or_default());
        let item = match (picked, row.id) {
            (Some(picked), Some(id)) => {
                let on = picked.contains(&id);
                let (glyph, tint) = if on {
                    ("check-circle-fill", t.accent)
                } else {
                    ("circle", t.text_subtle)
                };
                let (tap, hold) = (id.clone(), id);
                rows::list_item(
                    key,
                    crate::ui::row()
                        .gap(12.0)
                        .with_child(icon(glyph, CHECK, tint).prop("appear", true).label(if on {
                            "Selected"
                        } else {
                            "Not selected"
                        }))
                        .with_child(content.grow(1.0)),
                    t,
                )
                .tap(move |shell, cx| toggle(shell, &tap, cx))
                .long_press(move |shell, cx| toggle(shell, &hold, cx))
            }
            (Some(_), None) => col().with_key(key).pad_h(16.0).pad_v(10.0).with_child(
                crate::ui::row()
                    .gap(12.0)
                    .opacity(0.5)
                    .with_child(crate::ui::row().w(22.0))
                    .with_child(content.grow(1.0)),
            ),
            (None, id) => {
                let open = id.clone();
                match id {
                    Some(id) => {
                        let new_in = id.clone();
                        let new_label = format!("New task in {}", row.name);
                        let hold = id;
                        let body = crate::ui::row()
                            .gap(4.0)
                            .with_child(content.grow(1.0))
                            .with_child(icon_button(
                                "plus",
                                &new_label,
                                t.text_muted,
                                cx,
                                move |shell, cx| {
                                    shell.new_chat(Some(new_in.clone()), None, false, cx);
                                },
                            ));
                        rows::list_item(key, body, t)
                            .tap(move |shell, cx| {
                                chats::show(shell, open.clone(), cx);
                                shell.open(Screen::Chats, cx);
                            })
                            .long_press(move |shell, cx| toggle(shell, &hold, cx))
                    }
                    None => rows::list_item(key, content.pad_right(TOUCH + 4.0), t).tap(
                        move |shell, cx| {
                            chats::show(shell, open.clone(), cx);
                            shell.open(Screen::Chats, cx);
                        },
                    ),
                }
            }
        };
        list = list.with_child(item);
    }
    let new = icon_button("note-pencil", "New chat", t.text, cx, |shell, cx| {
        shell.new_chat(None, None, false, cx);
    });
    let ids = picked_ids(shell, cx);
    let bar = if picked.is_some() && !session.projects.list.is_empty() {
        picking_bar(ids.len() == session.projects.list.len(), cx)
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
