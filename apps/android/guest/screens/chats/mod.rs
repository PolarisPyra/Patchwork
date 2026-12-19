//! One project's chats, pinned ones first, then newest first as the Patchwork orders them.

pub(crate) mod actions;
pub(crate) mod rows;

use std::collections::HashSet;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::theme;
use crate::shared::CHECK;
use crate::shared::lists::OTHER_CHATS;
use crate::shared::matches;
use crate::shared::time::now_ms;

use crate::shell::Shell;
use crate::ui::{
    Cx, Ui as _, col, connection_banner, icon, icon_button, picked_haptic, row, scroll,
    selection_bar, top_bar,
};
use patchwork_protocol::chats::Chat;
use rows::{approval_counts, chat_row, empty_state, list_item, placeholder_rows, search_field};

/// How many chats at the top of a project's list fetch their messages when the list opens.
const PREFETCH: usize = 6;

/// What the screen keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The project shown; `None` for the chats in no project.
    project: Option<String>,
    /// Whether the search field is out.
    searching: bool,
    /// The text typed in the search field.
    query: String,
    /// Bumped to put `query` into the field.
    seq: u64,
    /// The chats picked, while picking.
    picked: Option<HashSet<String>>,
}

impl State {
    fn close_search(&mut self) {
        self.searching = false;
        self.query.clear();
        self.seq += 1;
    }
}

/// Whether a chat in project `chat_project` is listed under `project`: a chat whose project
/// is not among `projects` is listed with the chats in none.
fn belongs_to_project(
    chat_project: Option<&str>,
    project: Option<&str>,
    projects: &HashSet<&str>,
) -> bool {
    chat_project.filter(|id| projects.contains(id)) == project
}

/// The chats of `project` the screen lists for `query`, pinned ones first.
fn listed(project: Option<&str>, query: &str, cx: &App) -> Vec<Chat> {
    let session = Session::get(cx);
    let projects: HashSet<&str> = session
        .projects
        .list
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    let mut chats: Vec<Chat> = session
        .chats
        .list
        .iter()
        .filter(|chat| {
            chat.archived_at.is_none()
                && belongs_to_project(chat.project_id.as_deref(), project, &projects)
                && matches(&chat.title, query)
        })
        .cloned()
        .collect();
    chats.sort_by_key(|chat| !chat.pinned);
    chats
}

/// The ids of the chats listed now.
fn listed_ids(shell: &Shell, cx: &App) -> Vec<String> {
    let state = &shell.screens.chats;
    let query = state.query.trim().to_lowercase();
    listed(state.project.as_deref(), &query, cx)
        .into_iter()
        .map(|chat| chat.id)
        .collect()
}

/// The listed chats picked.
fn picked_ids(shell: &Shell, cx: &App) -> Vec<String> {
    let Some(picked) = &shell.screens.chats.picked else {
        return Vec::new();
    };
    listed_ids(shell, cx)
        .into_iter()
        .filter(|id| picked.contains(id))
        .collect()
}

/// Picks chat `id`, or drops it when picked, starting to pick if not yet.
fn toggle(shell: &mut Shell, id: &str, cx: &App) {
    picked_haptic(shell.screens.chats.picked.is_some(), cx);
    let picked = shell.screens.chats.picked.get_or_insert_with(HashSet::new);
    if !picked.remove(id) {
        picked.insert(id.to_string());
    }
    shell.refresh();
}

/// Stops picking.
fn stop(shell: &mut Shell) {
    shell.screens.chats.picked = None;
    shell.refresh();
}

/// The bar while picking: pin or unpin, archive and delete.
fn picking_bar(all: bool, pinned: bool, cx: &App) -> Element {
    let t = theme(cx);
    let actions = vec![
        icon_button(
            if pinned { "push-pin-slash" } else { "push-pin" },
            if pinned { "Unpin" } else { "Pin" },
            t.text,
            cx,
            move |shell, cx| {
                let ids = picked_ids(shell, cx);
                if !ids.is_empty() {
                    actions::pin_many(shell, &ids, !pinned, cx);
                    stop(shell);
                }
            },
        ),
        icon_button("archive", "Archive", t.text, cx, |shell, cx| {
            let ids = picked_ids(shell, cx);
            if !ids.is_empty() {
                actions::archive_many(shell, ids, cx);
                stop(shell);
            }
        }),
        icon_button("trash", "Delete", t.danger, cx, |shell, cx| {
            let ids = picked_ids(shell, cx);
            actions::confirm_delete_many(shell, ids, cx, stop);
        }),
    ];
    selection_bar(
        56.0,
        all,
        stop,
        |shell, all, cx| {
            let ids = if all {
                listed_ids(shell, cx).into_iter().collect()
            } else {
                HashSet::new()
            };
            shell.screens.chats.picked = Some(ids);
        },
        actions,
        cx,
    )
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chats;
    let session = Session::get(cx);
    let project = state.project.as_deref();
    let title = project
        .and_then(|id| session.projects.find(id))
        .map_or_else(|| OTHER_CHATS.to_string(), |p| p.name.clone());
    let query = state.query.trim().to_lowercase();
    let chats = listed(project, &query, cx);
    let pending = approval_counts(&session.approvals.list);
    let now = now_ms();
    let trailing = vec![
        icon_button(
            "magnifying-glass",
            if state.searching {
                "Close search"
            } else {
                "Search"
            },
            t.text,
            cx,
            |shell, _| {
                let state = &mut shell.screens.chats;
                if state.searching {
                    state.close_search();
                    loom_android::call("keyboard_hide", "");
                } else {
                    state.searching = true;
                }
                shell.refresh();
            },
        ),
        icon_button("plus", "New chat", t.text, cx, |shell, cx| {
            let project = shell.screens.chats.project.clone();
            shell.new_chat(project, None, false, cx);
        }),
    ];
    let picked = state.picked.as_ref();
    let count = picked.map_or(0, |picked| {
        chats
            .iter()
            .filter(|chat| picked.contains(&chat.id))
            .count()
    });
    let bar = if picked.is_some() && !chats.is_empty() {
        let ids = picked_ids(shell, cx);
        let pinned = actions::all_pinned(&ids, cx);
        picking_bar(count == chats.len(), pinned, cx)
    } else {
        top_bar(shell, &title, trailing, cx)
    };
    let mut screen = col().bg(t.bg_app).with_child(bar);
    if state.searching {
        screen = screen.with_child(
            col()
                .with_key("chats-search")
                .pad_h(16.0)
                .pad_bottom(8.0)
                .with_child(search_field(
                    &state.query,
                    state.seq,
                    "Search chats",
                    true,
                    cx,
                    |shell, query, cx| {
                        shell.screens.chats.query = query;
                        if shell.screens.chats.picked.is_some() && listed_ids(shell, cx).is_empty()
                        {
                            stop(shell);
                        }
                    },
                    |shell, _| {
                        let state = &mut shell.screens.chats;
                        state.query.clear();
                        state.seq += 1;
                        shell.refresh();
                    },
                )),
        );
    }
    let mut list = col().prop("animate_rows", true);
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
    if chats.is_empty() && query.is_empty() && !session.projects.loaded {
        list = list.with_child(placeholder_rows(t));
    } else if chats.is_empty() {
        list = list.with_child(empty_state(
            if query.is_empty() {
                "No chats here yet. Tap + to start one."
            } else {
                "No chats match."
            },
            t,
        ));
    }
    for chat in chats {
        let waiting = pending.get(&chat.id).copied().unwrap_or(0);
        let id = chat.id.clone();
        let content = chat_row(&chat, waiting, now, t);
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
        } else {
            let (open, hold) = (id.clone(), id.clone());
            list_item(format!("chat:{id}"), content, t)
                .tap(move |shell, cx| shell.open_chat(open.clone(), cx))
                .long_press(move |shell, cx| toggle(shell, &hold, cx))
        };
        list = list.with_child(item);
    }
    screen.with_child(scroll().with_key("chats-scroll").with_child(list))
}

/// Takes the back gesture to stop picking, else to close the search. Returns whether it did.
pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if shell.screens.chats.picked.is_some() {
        stop(shell);
        return true;
    }
    if !shell.screens.chats.searching {
        return false;
    }
    shell.screens.chats.close_search();
    loom_android::call("keyboard_hide", "");
    shell.refresh();
    true
}

/// Whether chats are picked or the search is out, which the back gesture closes.
pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.chats.picked.is_some() || shell.screens.chats.searching
}

/// The screen just came up.
pub(crate) fn shown(shell: &mut Shell, _cx: &mut Cx<'_>) {
    shell.screens.chats.picked = None;
}

/// Shows `project`'s chats, or with `None` the chats in no project, with the search cleared,
/// and fetches the messages of the chats at its top ahead.
pub(crate) fn show(shell: &mut Shell, project: Option<String>, cx: &mut Cx<'_>) {
    let state = &mut shell.screens.chats;
    state.project = project;
    state.picked = None;
    state.close_search();
    let ahead: Vec<String> = listed(state.project.as_deref(), "", cx)
        .into_iter()
        .take(PREFETCH)
        .map(|chat| chat.id)
        .collect();
    for id in ahead {
        Session::prefetch(id, cx);
    }
    shell.refresh();
}
