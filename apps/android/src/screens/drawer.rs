//! The app's menu: search, the places, and the chats running, pinned and recent.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};
use patchwork_mobile_drawer::drawer::{GroupKey, groups, search_chats};
use patchwork_mobile_shared::actions::title_of;
use patchwork_mobile_shared::time::{ago_ms, now_ms};
use patchwork_mobile_shared::{CONTROL_RADIUS, DEV_BUILD, TOUCH, matches};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::screens::chats::actions;
use crate::screens::chats::rows::{approval_badge, approval_counts, live_dot};
use crate::shell::{Place, Shell};
use crate::ui::{Cx, Ui as _, col, icon, icon_button, row, scroll, spacer, text};

/// The height of one row in the menu.
const ROW: f32 = 36.0;
/// The width of a chat row's trailing time or count.
const TRAILING: f32 = 36.0;

/// What the menu keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The text typed in the search field.
    query: String,
    /// Bumped to put `query` into the field.
    seq: u64,
    /// The projects whose threads a tap on their heading folded away.
    folded: HashSet<Option<String>>,
}

impl State {
    fn clear(&mut self) {
        self.query.clear();
        self.seq += 1;
    }

    fn fold(&mut self, project: Option<String>) {
        if !self.folded.remove(&project) {
            self.folded.insert(project);
        }
    }
}

/// Where a chat's row is listed, which decides the space after its `#`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Under its project, or among the chats in no project.
    Listed,
    /// Among what a search found.
    Found,
}

/// A section's quiet heading.
fn heading(words: &str, t: &Theme) -> Element {
    text(words.to_uppercase())
        .size(fs_sm())
        .bold()
        .fg(t.text_muted)
        .lines(1)
        .pad_h(12.0)
        .pad_top(12.0)
        .pad_bottom(4.0)
}

/// A row of the menu, `ROW` tall with rounded corners.
fn menu_row(key: String, t: &Theme) -> Element {
    row()
        .with_key(key)
        .h(ROW)
        .pad_h(12.0)
        .radius(CONTROL_RADIUS)
        .press(t.bg_hover)
}

/// A place the menu leads to, with `count` at its right when there is one.
fn place(
    key: &str,
    glyph: &str,
    label: &str,
    count: usize,
    highlight: bool,
    to: Place,
    t: &Theme,
) -> Element {
    let mut item = menu_row(key.to_string(), t)
        .gap(12.0)
        .with_child(icon(glyph, 20.0, t.text_muted))
        .with_child(text(label).size(fs_md()).fg(t.text).lines(1).grow(1.0));
    if count > 0 {
        let number = text(count.to_string()).size(fs_sm());
        item = item.with_child(if highlight {
            number.bold().fg(t.warning)
        } else {
            number.fg(t.text_muted)
        });
    }
    item.tap(move |shell, cx| shell.go_to(to.clone(), cx))
}

/// Chat `chat`'s row, lit when it is `open`.
fn chat_row(kind: Kind, chat: &Chat, open: bool, waiting: usize, now: u64, t: &Theme) -> Element {
    let live = chat.status == ChatStatus::Running;
    let section = match kind {
        Kind::Listed => "chat",
        Kind::Found => "found",
    };
    let mut trailing = row().w(TRAILING).justify("end");
    if waiting > 0 {
        trailing = trailing.with_child(approval_badge(waiting, t));
    } else if live {
        trailing = trailing.with_child(live_dot(t));
    } else {
        trailing = trailing.with_child(
            text(ago_ms(chat.updated_at, now))
                .size(fs_sm())
                .fg(t.text_subtle)
                .lines(1),
        );
    }
    let mut item = menu_row(format!("{section}:{}", chat.id), t)
        .gap(match kind {
            Kind::Listed => 6.0,
            Kind::Found => 12.0,
        })
        .with_child(
            row()
                .w(20.0)
                .h(20.0)
                .justify("center")
                .with_child(text("#").size(fs_md()).fg(t.text_muted)),
        )
        .with_child(
            text(title_of(chat))
                .size(fs_md())
                .fg(t.text)
                .lines(1)
                .grow(1.0),
        )
        .with_child(trailing);
    if open {
        item = item.bg(patchwork_mobile_shared::lit(t));
    }
    let id = chat.id.clone();
    item.tap(move |shell, cx| shell.go_to(Place::OpenChat(id.clone()), cx))
        .long_press({
            let chat = chat.clone();
            move |shell, _| actions::chat_menu(shell, &chat)
        })
}

/// The menu of project `project`, named `name`, whose new chat comes up first.
fn hold_project(shell: &mut Shell, project: &str, name: &str) {
    let chat_in = project.to_string();
    actions::project_menu(shell, project.to_string(), name, move |shell, cx| {
        shell.go_to(Place::NewChat(Some(chat_in.clone())), cx);
    });
}

/// Project `project`'s heading over its threads, `folded` or not; a tap folds them away or
/// lists them again.
fn project_heading(project: Option<String>, name: &str, folded: bool, t: &Theme) -> Element {
    let key = format!("project:{}", project.as_deref().unwrap_or_default());
    let mut item = menu_row(key, t)
        .gap(4.0)
        .with_child(icon(
            if folded { "caret-right" } else { "caret-down" },
            12.0,
            t.text_muted,
        ))
        .with_child(
            text(name.to_uppercase())
                .size(fs_sm())
                .bold()
                .fg(t.text_muted)
                .lines(1)
                .grow(1.0),
        );
    if let Some(id) = project.clone() {
        let name = name.to_string();
        item = item.long_press(move |shell, _| hold_project(shell, &id, &name));
    }
    item.tap(move |shell, _| {
        shell.screens.drawer.fold(project.clone());
        shell.refresh();
    })
}

/// A project a search found; a tap shows its chats.
fn found_project(id: String, name: String, t: &Theme) -> Element {
    let open = id.clone();
    menu_row(format!("found-project:{id}"), t)
        .gap(12.0)
        .with_child(icon("folder-simple", 20.0, t.text_muted))
        .with_child(
            text(name.clone())
                .size(fs_md())
                .fg(t.text)
                .lines(1)
                .grow(1.0),
        )
        .tap(move |shell, cx| shell.go_to(Place::OpenProject(Some(open.clone())), cx))
        .long_press(move |shell, _| hold_project(shell, &id, &name))
}

/// A quiet line saying why the list is empty.
fn note(words: &str, t: &Theme) -> Element {
    text(words)
        .with_key("note")
        .size(fs_sm())
        .fg(t.text_muted)
        .pad_h(12.0)
        .pad_top(16.0)
}

/// The rows when nothing is searched: the places, then the chats in no project and each
/// project's threads.
fn listed(state: &State, t: &Theme, cx: &App) -> Vec<Element> {
    let session = Session::get(cx);
    let open = session.chats.open.as_deref();
    let pending: HashMap<String, usize> = approval_counts(&session.approvals.list);
    let waiting = session.approvals.list.len();
    let archived = session
        .chats
        .list
        .iter()
        .filter(|chat| chat.archived_at.is_some())
        .count();
    let now = now_ms();
    let mut body = vec![
        place(
            "projects",
            "folder-simple",
            "Projects",
            0,
            false,
            Place::Projects,
            t,
        ),
        place(
            "approvals",
            "bell",
            "Approvals",
            waiting,
            waiting > 0,
            Place::Approvals,
            t,
        ),
        place(
            "archived",
            "archive",
            "Archived",
            archived,
            false,
            Place::Archived,
            t,
        ),
    ];
    let parts = groups(&session.chats.list, &session.projects.list);
    let row_of = |chat: &Chat| {
        let count = pending.get(&chat.id).copied().unwrap_or(0);
        let lit = open == Some(chat.id.as_str());
        chat_row(Kind::Listed, chat, lit, count, now, t)
    };
    if !parts.chats.is_empty() {
        body.push(heading("Chats", t).with_key("chats-heading"));
        body.extend(parts.chats.iter().map(|chat| row_of(chat)));
    }
    if !parts.projects.is_empty() {
        body.push(heading("Projects", t).with_key("projects-heading"));
        for group in &parts.projects {
            let GroupKey::Project(id) = &group.key;
            let folded = state.folded.contains(id);
            body.push(project_heading(id.clone(), &group.name, folded, t));
            if !folded {
                body.extend(group.chats.iter().map(|chat| row_of(chat)));
            }
        }
    }
    if parts.chats.is_empty() && parts.projects.is_empty() && session.projects.loaded {
        body.push(note("Your chats show here once you start one.", t));
    }
    body
}

/// The rows a search for `query` found: chats by title, then projects by name.
fn found(query: &str, t: &Theme, cx: &App) -> Vec<Element> {
    let session = Session::get(cx);
    let open = session.chats.open.as_deref();
    let pending = approval_counts(&session.approvals.list);
    let now = now_ms();
    let mut body = Vec::new();
    let chats = search_chats(&session.chats.list, query);
    if !chats.is_empty() {
        body.push(heading("Chats", t).with_key("chats-heading"));
        for chat in chats {
            let count = pending.get(&chat.id).copied().unwrap_or(0);
            let lit = open == Some(chat.id.as_str());
            body.push(chat_row(Kind::Found, chat, lit, count, now, t));
        }
    }
    let projects: Vec<_> = session
        .projects
        .list
        .iter()
        .filter(|project| matches(&project.name, query))
        .collect();
    if !projects.is_empty() {
        body.push(heading("Projects", t).with_key("projects-heading"));
        for project in projects {
            body.push(found_project(project.id.clone(), project.name.clone(), t));
        }
    }
    if body.is_empty() {
        body.push(note("Nothing matches.", t));
    }
    body
}

/// The menu.
pub(crate) fn view(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.drawer;
    let query = state.query.trim();
    let body = if query.is_empty() {
        listed(state, t, cx)
    } else {
        found(query, t, cx)
    };
    let search = crate::screens::chats::rows::search_field(
        &state.query,
        state.seq,
        "Search chats and projects",
        false,
        cx,
        |shell, query, _| shell.screens.drawer.query = query,
        |shell, _| {
            shell.screens.drawer.clear();
            shell.refresh();
        },
    );
    let mut footer = row().pad(12.0).gap(8.0).with_child(icon_button(
        "gear-six",
        "Settings",
        t.text,
        cx,
        |shell, cx| {
            shell.go_to(Place::Settings, cx);
        },
    ));
    if DEV_BUILD {
        footer = footer.with_child(text("Dev").size(fs_sm()).fg(t.text_muted));
    }
    footer = footer.with_child(spacer()).with_child(
        row()
            .h(TOUCH)
            .pad_h(16.0)
            .gap(8.0)
            .radius(TOUCH / 2.0)
            .bg(t.text)
            .press(t.text_muted)
            .with_child(icon("plus", 18.0, t.bg_app))
            .with_child(text("New chat").size(fs_md()).bold().fg(t.bg_app))
            .tap(|shell, cx| shell.go_to(Place::NewChat(None), cx)),
    );
    col()
        .pad_top(12.0)
        .with_child(col().pad_h(12.0).pad_bottom(8.0).with_child(search))
        .with_child(
            scroll().with_child(
                col()
                    .pad_h(8.0)
                    .pad_bottom(8.0)
                    .gap(2.0)
                    .with_children(body),
            ),
        )
        .with_child(footer)
}

/// The menu just slid out: it starts with the search cleared.
pub(crate) fn opened(shell: &mut Shell, _cx: &mut Cx<'_>) {
    shell.screens.drawer.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_folds_a_project_away_and_another_lists_it_again() {
        let mut state = State::default();
        state.fold(Some("p".into()));
        assert!(state.folded.contains(&Some("p".to_string())));
        state.fold(Some("p".into()));
        assert!(state.folded.is_empty());
    }

    #[test]
    fn clearing_empties_the_search_and_refills_the_field() {
        let mut state = State {
            query: "patch".into(),
            ..State::default()
        };
        state.clear();
        assert!(state.query.is_empty());
        assert_eq!(state.seq, 1);
    }
}
