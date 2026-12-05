//! One project's chats, pinned ones first, then newest first as the Patchwork orders them.

// Rust guideline compliant 2026-10-09

pub(crate) mod actions;
pub(crate) mod rows;

use std::collections::HashSet;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::theme;
use patchwork_mobile::shared::matches;
use patchwork_mobile::shared::time::now_ms;

use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, icon_button, scroll, top_bar};
use patchwork_protocol::chats::Chat;
use rows::{approval_counts, chat_row, empty_state, list_item, search_field};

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

/// The screen.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chats;
    let session = Session::get(cx);
    let project = state.project.as_deref();
    let title = project
        .and_then(|id| session.projects.find(id))
        .map_or_else(|| "Other chats".to_string(), |p| p.name.clone());
    let query = state.query.trim().to_lowercase();
    let chats = listed(project, &query, cx);
    let pending = approval_counts(&session.approvals.list);
    let now = now_ms();
    let trailing = vec![
        icon_button("magnifying-glass", "Search", t.text, cx, |shell, _| {
            let state = &mut shell.screens.chats;
            if state.searching {
                state.close_search();
                loom_android::call("keyboard_hide", "");
            } else {
                state.searching = true;
            }
            shell.refresh();
        }),
        icon_button("plus", "New chat", t.text, cx, |shell, cx| {
            let project = shell.screens.chats.project.clone();
            shell.new_chat(project, false, cx);
        }),
    ];
    let mut screen = col()
        .bg(t.bg_app)
        .with_child(top_bar(shell, &title, trailing, cx));
    if state.searching {
        screen = screen.with_child(col().pad_h(16.0).pad_bottom(8.0).with_child(search_field(
            &state.query,
            state.seq,
            "Search chats",
            true,
            cx,
            |shell, query, _| shell.screens.chats.query = query,
            |shell, _| {
                let state = &mut shell.screens.chats;
                state.query.clear();
                state.seq += 1;
                shell.refresh();
            },
        )));
    }
    let mut list = col();
    if chats.is_empty() {
        list = list.with_child(empty_state(
            if query.is_empty() {
                "No chats here yet. Tap + to start one."
            } else {
                "No chats match"
            },
            t,
        ));
    }
    for chat in chats {
        let waiting = pending.get(&chat.id).copied().unwrap_or(0);
        let id = chat.id.clone();
        list = list.with_child(
            list_item(format!("chat:{id}"), chat_row(&chat, waiting, now, t), t)
                .tap(move |shell, cx| shell.open_chat(id.clone(), cx))
                .long_press(move |shell, _| actions::chat_menu(shell, &chat)),
        );
    }
    screen.with_child(scroll().with_child(list))
}

/// Takes the back gesture to close the search. Returns whether it did.
pub(crate) fn back(shell: &mut Shell, _cx: &mut Cx<'_>) -> bool {
    if !shell.screens.chats.searching {
        return false;
    }
    shell.screens.chats.close_search();
    loom_android::call("keyboard_hide", "");
    shell.refresh();
    true
}

/// Whether the search is out, which the back gesture closes.
pub(crate) fn has_back(shell: &Shell) -> bool {
    shell.screens.chats.searching
}

/// The screen just came up.
pub(crate) fn shown(_shell: &mut Shell, _cx: &mut Cx<'_>) {}

/// Shows `project`'s chats, or with `None` the chats in no project, with the search cleared,
/// and fetches the messages of the chats at its top ahead.
pub(crate) fn show(shell: &mut Shell, project: Option<String>, cx: &mut Cx<'_>) {
    let state = &mut shell.screens.chats;
    state.project = project;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_is_listed_under_its_known_project_or_with_none() {
        let projects: HashSet<&str> = ["a"].into_iter().collect();
        assert!(belongs_to_project(Some("a"), Some("a"), &projects));
        assert!(!belongs_to_project(Some("a"), None, &projects));
        assert!(belongs_to_project(Some("gone"), None, &projects));
        assert!(belongs_to_project(None, None, &projects));
        assert!(!belongs_to_project(None, Some("a"), &projects));
    }

    #[test]
    fn closing_the_search_clears_it_and_refills_the_field() {
        let mut state = State {
            searching: true,
            query: "fix".into(),
            ..State::default()
        };
        state.close_search();
        assert!(!state.searching);
        assert!(state.query.is_empty());
        assert_eq!(state.seq, 1);
    }
}
