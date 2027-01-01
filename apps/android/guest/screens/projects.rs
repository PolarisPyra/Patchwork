//! The projects on the Patchwork, each with its newest chat.

use std::collections::{HashMap, HashSet};

use crate::shared::prefs::MobilePrefs;
use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_ui::{fs_sm, theme};
use crate::shared::lists::project_rows;
use crate::shared::time::{ago_ms, now_ms};
use crate::shared::{RowStatus, TOUCH, count, matches};
use patchwork_protocol::chats::Chat;

use crate::screens::chats::{self, actions, rows};
use crate::shell::{Screen, Shell};
use crate::ui::{
    Cx, Ui as _, col, compat_banner, connection_notice, icon, icon_button, picked_haptic, row,
    scroll, selection_bar, text, top_bar,
};

/// What the screen keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// Whether the search field is open.
    searching: bool,
    /// The text typed in the search field.
    query: String,
    /// Bumped to put `query` into the field.
    seq: u64,
    /// The projects picked, while picking.
    picked: Option<HashSet<String>>,
}

impl State {
    fn close_search(&mut self) {
        self.searching = false;
        self.query.clear();
        self.seq += 1;
    }
}

/// The active projects currently listed (matching any search query).
fn listed_ids(shell: &Shell, cx: &App) -> Vec<String> {
    let query = shell.screens.projects.query.trim();
    Session::get(cx)
        .projects
        .list
        .iter()
        .filter(|project| {
            project.archived_at.is_none() && (query.is_empty() || matches(&project.name, query))
        })
        .map(|project| project.id.clone())
        .collect()
}

/// The active projects picked that are still listed.
fn picked_ids(shell: &Shell, cx: &App) -> Vec<String> {
    let Some(picked) = &shell.screens.projects.picked else {
        return Vec::new();
    };
    listed_ids(shell, cx)
        .into_iter()
        .filter(|id| picked.contains(id))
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

/// The bar while picking: pin or unpin, archive, and remove.
fn picking_bar(all: bool, pinned: bool, cx: &App) -> Element {
    let t = theme(cx);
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
            shell.screens.projects.picked = Some(ids);
        },
        vec![
            icon_button(
                if pinned { "push-pin-slash" } else { "push-pin" },
                if pinned { "Unpin" } else { "Pin" },
                t.text,
                cx,
                move |shell, cx| {
                    let ids = picked_ids(shell, cx);
                    if !ids.is_empty() {
                        actions::pin_projects(shell, &ids, !pinned, cx);
                        stop(shell);
                    }
                },
            ),
            icon_button("archive", "Archive", t.text, cx, |shell, cx| {
                let ids = picked_ids(shell, cx);
                if !ids.is_empty() {
                    actions::archive_projects(shell, ids, cx);
                    stop(shell);
                }
            }),
            icon_button("trash", "Remove", t.danger, cx, |shell, cx| {
                let ids = picked_ids(shell, cx);
                actions::confirm_remove_many(shell, ids, cx, stop);
            }),
        ],
        cx,
    )
}

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.projects;
    let session = Session::get(cx);
    let now = now_ms();
    let query = state.query.trim();
    let mut list = col().prop("animate_rows", !MobilePrefs::get(cx).motion_reduced());
    if let Some(banner) = compat_banner(cx) {
        list = list.with_child(col().pad_h(16.0).pad_top(8.0).with_child(banner));
    }
    if let Some(notice) = connection_notice(session, cx) {
        list = list.with_child(notice);
    }
    let picked = state.picked.as_ref();
    let mut listed = project_rows(
        &session.projects,
        &session.chats.list,
        MobilePrefs::get(cx).project_sort,
    );
    if !query.is_empty() {
        listed.retain(|row| matches(&row.name, query));
    }
    let pending = rows::approval_counts(&session.approvals.list);
    let by_id: HashMap<&str, &Chat> = session
        .chats
        .list
        .iter()
        .map(|chat| (chat.id.as_str(), chat))
        .collect();
    if listed.is_empty() && query.is_empty() && !session.projects.loaded {
        list = list.with_child(rows::placeholder_rows(t));
    } else if listed.is_empty() {
        list = list.with_child(rows::empty_state(
            if query.is_empty() {
                "No projects yet. Add a folder in Patchwork on your computer, or tap the pencil to start a chat."
            } else {
                "No projects match."
            },
            t,
        ));
    }
    for project_row in listed {
        let status = RowStatus::highest(project_row.ids.iter().filter_map(|id| {
            by_id.get(id.as_str()).map(|chat| {
                let waiting = pending.get(id).copied().unwrap_or(0);
                RowStatus::of(chat, waiting, false)
            })
        }));
        let time = project_row
            .latest
            .as_ref()
            .map_or_else(String::new, |(_, at)| ago_ms(*at, now));
        let preview = project_row.latest.as_ref().map_or_else(
            || count(project_row.chats, "chat", "chats"),
            |(title, _)| title.clone(),
        );
        let title_el = rows::row_title(project_row.name.clone(), status, t.text, true, t);
        let title = if project_row.pinned {
            row()
                .gap(4.0)
                .grow(1.0)
                .with_child(icon("push-pin-fill", 13.0, t.text_muted))
                .with_child(title_el)
        } else {
            title_el
        };
        let content = rows::list_row(
            rows::mark("folder-simple", t),
            title,
            time,
            text(preview).size(fs_sm()).fg(t.text_muted).lines(1),
            t,
        );
        let key = format!("project:{}", project_row.id.as_deref().unwrap_or_default());
        let item =
            match (picked, project_row.id) {
                (Some(picked), Some(id)) => {
                    rows::picked_item(key, &id, picked.contains(&id), content, t, toggle)
                }
                (Some(_), None) => col().with_key(key).pad_h(16.0).pad_v(10.0).with_child(
                    row()
                        .gap(12.0)
                        .opacity(0.5)
                        .with_child(row().w(22.0))
                        .with_child(content.grow(1.0)),
                ),
                (None, id) => {
                    let open = id.clone();
                    match id {
                        Some(id) => {
                            let new_in = id.clone();
                            let new_label = format!("New task in {}", project_row.name);
                            let hold = id;
                            let body = row().gap(4.0).with_child(content.grow(1.0)).with_child(
                                icon_button(
                                    "plus",
                                    &new_label,
                                    t.text_muted,
                                    cx,
                                    move |shell, cx| {
                                        shell.new_chat(Some(new_in.clone()), None, false, cx);
                                    },
                                ),
                            );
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
    let trailing = vec![
        icon_button(
            "magnifying-glass",
            if state.searching {
                "Close search"
            } else {
                "Search projects"
            },
            t.text,
            cx,
            |shell, _| {
                let state = &mut shell.screens.projects;
                if state.searching {
                    state.close_search();
                    loom_android::call("keyboard_hide", "");
                } else {
                    state.searching = true;
                }
                shell.refresh();
            },
        ),
        icon_button(
            "sort-ascending",
            "Sort projects",
            t.text,
            cx,
            |shell, cx| {
                actions::project_sort_menu(shell, cx);
            },
        ),
        icon_button("note-pencil", "New chat", t.text, cx, |shell, cx| {
            shell.new_chat(None, None, false, cx);
        }),
    ];
    let active_ids = listed_ids(shell, cx);
    let ids = picked_ids(shell, cx);
    let bar = if picked.is_some() && !active_ids.is_empty() {
        let pinned = actions::all_projects_pinned(&ids, cx);
        picking_bar(ids.len() == active_ids.len(), pinned, cx)
    } else {
        top_bar(shell, "Projects", trailing, cx)
    };
    let mut screen = col().bg(t.bg_app).with_child(bar);
    if state.searching {
        screen = screen.with_child(
            col()
                .with_key("projects-search")
                .pad_h(16.0)
                .pad_bottom(8.0)
                .with_child(rows::search_field(
                    &state.query,
                    state.seq,
                    "Search projects",
                    true,
                    cx,
                    |shell, query, cx| {
                        shell.screens.projects.query = query;
                        if shell.screens.projects.picked.is_some()
                            && listed_ids(shell, cx).is_empty()
                        {
                            stop(shell);
                        }
                    },
                    |shell, _| {
                        let state = &mut shell.screens.projects;
                        state.query.clear();
                        state.seq += 1;
                        shell.refresh();
                    },
                )),
        );
    }
    screen.with_child(scroll().with_key("projects-scroll").with_child(list))
}

/// Takes the back gesture to stop picking, else to close the search. Returns whether it did.
pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if shell.screens.projects.picked.is_some() {
        stop(shell);
        return true;
    }
    if !shell.screens.projects.searching {
        return false;
    }
    shell.screens.projects.close_search();
    loom_android::call("keyboard_hide", "");
    shell.refresh();
    true
}

/// Whether projects are picked or search is open, which the back gesture stops.
pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.projects.picked.is_some() || shell.screens.projects.searching
}

/// The screen just came up.
pub(crate) fn shown(shell: &mut Shell, cx: &mut Cx<'_>) {
    shell.screens.projects.picked = None;
    Session::load_projects(cx);
}
