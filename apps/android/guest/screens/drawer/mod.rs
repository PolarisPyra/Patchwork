//! The app's menu: search, the places, and the chats running, pinned and recent.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, Session};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};
use patchwork_mobile::drawer::{GroupKey, groups, search_chats};
use patchwork_mobile::shared::actions::title_of;
use patchwork_mobile::shared::time::{ago_ms, now_ms};
use patchwork_mobile::shared::{CONTROL_RADIUS, DEV_BUILD, TOUCH, matches};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::screens::chat::gate;
use crate::screens::chats::actions;
use crate::screens::chats::rows::{approval_badge, approval_counts, live_dot};
use crate::shell::{Place, Shell};
use crate::ui::{Cx, Ui as _, col, icon, icon_button, row, scroll, spacer, text};

/// The height of one row in the menu.
const ROW: f32 = TOUCH;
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
    /// What is being picked, while picking.
    picking: Option<Pick>,
    /// The chats or projects picked.
    picked: HashSet<String>,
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

/// What a pick holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// Chats, to archive or delete.
    Chats,
    /// Projects, to remove from Patchwork.
    Projects,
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

/// Chat `chat`'s row, lit when it is `open`, with its check while picking.
fn chat_row(
    kind: Kind,
    chat: &Chat,
    open: bool,
    picked: Option<bool>,
    waiting: usize,
    now: u64,
    t: &Theme,
) -> Element {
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
    let mut item = menu_row(format!("{section}:{}", chat.id), t).gap(match (kind, picked) {
        (Kind::Listed, None) => 6.0,
        _ => 12.0,
    });
    if let Some(on) = picked {
        item = item.with_child(check(on, t));
    }
    if chat.pinned {
        item = item.with_child(icon("push-pin-fill", 14.0, t.text_muted));
    }
    item = item
        .with_child(
            text(title_of(chat))
                .size(fs_md())
                .fg(t.text)
                .lines(1)
                .grow(1.0),
        )
        .with_child(trailing);
    if open {
        item = item.bg(patchwork_mobile::shared::lit(t));
    }
    let (tap, hold) = (chat.id.clone(), chat.id.clone());
    let item = if picked.is_some() {
        item.tap(move |shell, _| toggle(shell, Pick::Chats, &tap))
    } else {
        item.tap(move |shell, cx| shell.go_to(Place::OpenChat(tap.clone()), cx))
    };
    item.long_press(move |shell, _| toggle(shell, Pick::Chats, &hold))
}

/// The check of a row while picking `on` or not.
fn check(on: bool, t: &Theme) -> Element {
    let (glyph, tint) = if on {
        ("check-circle-fill", t.accent)
    } else {
        ("circle", t.text_subtle)
    };
    icon(glyph, 20.0, tint)
}

/// The ids of the chats or projects, by `pick`, the menu shows now.
fn shown_ids(state: &State, pick: Pick, cx: &App) -> Vec<String> {
    let session = Session::get(cx);
    let query = state.query.trim();
    if pick == Pick::Projects {
        return session
            .projects
            .list
            .iter()
            .filter(|project| query.is_empty() || matches(&project.name, query))
            .map(|project| project.id.clone())
            .collect();
    }
    if !query.is_empty() {
        return search_chats(&session.chats.list, query)
            .into_iter()
            .map(|chat| chat.id.clone())
            .collect();
    }
    let parts = groups(&session.chats.list, &session.projects.list);
    let mut ids: Vec<String> = parts.chats.iter().map(|chat| chat.id.clone()).collect();
    for group in &parts.projects {
        let GroupKey::Project(id) = &group.key;
        if !state.folded.contains(id) {
            ids.extend(group.chats.iter().map(|chat| chat.id.clone()));
        }
    }
    ids
}

/// The chats or projects picked that are still there, archived chats aside.
fn picked_ids(state: &State, cx: &App) -> Vec<String> {
    let session = Session::get(cx);
    match state.picking {
        None => Vec::new(),
        Some(Pick::Chats) => session
            .chats
            .list
            .iter()
            .filter(|chat| chat.archived_at.is_none() && state.picked.contains(&chat.id))
            .map(|chat| chat.id.clone())
            .collect(),
        Some(Pick::Projects) => session
            .projects
            .list
            .iter()
            .filter(|project| state.picked.contains(&project.id))
            .map(|project| project.id.clone())
            .collect(),
    }
}

/// Whether `id` is picked while picking `pick`; `None` when not picking `pick`.
fn picked(state: &State, pick: Pick, id: &str) -> Option<bool> {
    (state.picking == Some(pick)).then(|| state.picked.contains(id))
}

/// Picks `id`, or drops it when picked, starting to pick `pick` if not yet.
fn toggle(shell: &mut Shell, pick: Pick, id: &str) {
    let state = &mut shell.screens.drawer;
    if state.picking != Some(pick) {
        state.picking = Some(pick);
        state.picked.clear();
    }
    if !state.picked.remove(id) {
        state.picked.insert(id.to_string());
    }
    shell.refresh();
}

/// Stops picking.
fn stop(shell: &mut Shell) {
    shell.screens.drawer.picking = None;
    shell.screens.drawer.picked.clear();
    shell.refresh();
}

/// The bar while picking `pick`: close, select all, then pin or unpin,
/// archive and delete for chats, or remove for projects.
fn picking_bar(pick: Pick, all: bool, pinned: bool, cx: &App) -> Element {
    let t = theme(cx);
    let (glyph, label) = if all {
        ("check-circle-fill", "Clear selection")
    } else {
        ("circle", "Select all")
    };
    let tint = if all { t.accent } else { t.text };
    let mut bar = row()
        .h(TOUCH)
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
    bar = bar.with_child(icon_button(glyph, label, tint, cx, move |shell, cx| {
        let ids = if all {
            HashSet::new()
        } else {
            shown_ids(&shell.screens.drawer, pick, cx)
                .into_iter()
                .collect()
        };
        shell.screens.drawer.picked = ids;
        shell.refresh();
    }));
    match pick {
        Pick::Chats => bar
            .with_child(icon_button(
                if pinned { "push-pin-slash" } else { "push-pin" },
                if pinned { "Unpin" } else { "Pin" },
                t.text,
                cx,
                move |shell, cx| {
                    let ids = picked_ids(&shell.screens.drawer, cx);
                    if !ids.is_empty() {
                        actions::pin_many(shell, &ids, !pinned, cx);
                        stop(shell);
                    }
                },
            ))
            .with_child(icon_button(
                "archive",
                "Archive",
                t.text,
                cx,
                |shell, cx| {
                    let ids = picked_ids(&shell.screens.drawer, cx);
                    if !ids.is_empty() {
                        actions::archive_many(shell, ids, cx);
                        stop(shell);
                    }
                },
            ))
            .with_child(icon_button("trash", "Delete", t.danger, cx, |shell, cx| {
                let ids = picked_ids(&shell.screens.drawer, cx);
                actions::confirm_delete_many(shell, ids, cx, stop);
            })),
        Pick::Projects => bar.with_child(icon_button(
            "minus-circle",
            "Remove",
            t.danger,
            cx,
            |shell, cx| {
                let ids = picked_ids(&shell.screens.drawer, cx);
                actions::confirm_remove_many(shell, ids, cx, stop);
            },
        )),
    }
}

/// Project `project`'s heading over its threads, `folded` or not, with its check while
/// `picked`; a tap folds them away or lists them again, or while picking ticks it.
fn project_heading(
    project: Option<String>,
    name: &str,
    folded: bool,
    picked: Option<bool>,
    t: &Theme,
) -> Element {
    let key = format!("project:{}", project.as_deref().unwrap_or_default());
    let mark = match picked {
        Some(on) => check(on, t),
        None => icon(
            if folded { "caret-right" } else { "caret-down" },
            12.0,
            t.text_muted,
        ),
    };
    let mut item = menu_row(key, t)
        .gap(if picked.is_some() { 12.0 } else { 4.0 })
        .with_child(mark)
        .with_child(
            text(name.to_uppercase())
                .size(fs_sm())
                .bold()
                .fg(t.text_muted)
                .lines(1)
                .grow(1.0),
        );
    if let Some(id) = project.clone() {
        if picked.is_some() {
            let tap = id.clone();
            return item
                .tap(move |shell, _| toggle(shell, Pick::Projects, &tap))
                .long_press(move |shell, _| toggle(shell, Pick::Projects, &id));
        }
        item = item.long_press(move |shell, _| toggle(shell, Pick::Projects, &id));
    }
    item.tap(move |shell, _| {
        shell.screens.drawer.fold(project.clone());
        shell.refresh();
    })
}

/// A project a search found, with its check while `picked`; a tap shows its chats, or while
/// picking ticks it.
fn found_project(id: String, name: String, picked: Option<bool>, t: &Theme) -> Element {
    let mark = match picked {
        Some(on) => check(on, t),
        None => icon("folder-simple", 20.0, t.text_muted),
    };
    let item = menu_row(format!("found-project:{id}"), t)
        .gap(12.0)
        .with_child(mark)
        .with_child(text(name).size(fs_md()).fg(t.text).lines(1).grow(1.0));
    let tap = id.clone();
    let item = if picked.is_some() {
        item.tap(move |shell, _| toggle(shell, Pick::Projects, &tap))
    } else {
        item.tap(move |shell, cx| shell.go_to(Place::OpenProject(Some(tap.clone())), cx))
    };
    item.long_press(move |shell, _| toggle(shell, Pick::Projects, &id))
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
        )
        .long_press(|shell, cx| {
            let ids: Vec<String> =
                patchwork_mobile::archived::archived(&Session::get(cx).chats.list)
                    .into_iter()
                    .map(|chat| chat.id.clone())
                    .collect();
            actions::archive_menu(shell, &ids);
        }),
    ];
    let parts = groups(&session.chats.list, &session.projects.list);
    let row_of = |chat: &Chat| {
        let count = pending.get(&chat.id).copied().unwrap_or(0);
        let lit = open == Some(chat.id.as_str());
        let on = picked(state, Pick::Chats, &chat.id);
        chat_row(Kind::Listed, chat, lit, on, count, now, t)
    };
    let projects_only = state.picking == Some(Pick::Projects);
    if !parts.chats.is_empty() && !projects_only {
        body.push(heading("Chats", t).with_key("chats-heading"));
        body.extend(parts.chats.iter().map(|chat| row_of(chat)));
    }
    if !parts.projects.is_empty() {
        body.push(heading("Projects", t).with_key("projects-heading"));
        for group in &parts.projects {
            let GroupKey::Project(id) = &group.key;
            let folded = state.folded.contains(id);
            let on = id
                .as_deref()
                .and_then(|id| picked(state, Pick::Projects, id));
            body.push(project_heading(id.clone(), &group.name, folded, on, t));
            if !folded && !projects_only {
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
fn found(state: &State, query: &str, t: &Theme, cx: &App) -> Vec<Element> {
    let session = Session::get(cx);
    let open = session.chats.open.as_deref();
    let pending = approval_counts(&session.approvals.list);
    let now = now_ms();
    let mut body = Vec::new();
    let chats = search_chats(&session.chats.list, query);
    if !chats.is_empty() && state.picking != Some(Pick::Projects) {
        body.push(heading("Chats", t).with_key("chats-heading"));
        for chat in chats {
            let count = pending.get(&chat.id).copied().unwrap_or(0);
            let lit = open == Some(chat.id.as_str());
            let on = picked(state, Pick::Chats, &chat.id);
            body.push(chat_row(Kind::Found, chat, lit, on, count, now, t));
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
            let on = picked(state, Pick::Projects, &project.id);
            body.push(found_project(
                project.id.clone(),
                project.name.clone(),
                on,
                t,
            ));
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
        found(state, query, t, cx)
    };
    let top = if let Some(pick) = state.picking {
        let shown = shown_ids(state, pick, cx);
        let all = !shown.is_empty() && shown.iter().all(|id| state.picked.contains(id));
        let pinned = pick == Pick::Chats && actions::all_pinned(&picked_ids(state, cx), cx);
        picking_bar(pick, all, pinned, cx)
    } else {
        crate::screens::chats::rows::search_field(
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
        )
    };
    let mut footer = row()
        .pad(12.0)
        .gap(8.0)
        .with_child(icon_button(
            "gear-six",
            "Settings",
            t.text,
            cx,
            |shell, cx| {
                shell.go_to(Place::Settings, cx);
            },
        ))
        .with_child(icon_button("gauge", "Usage", t.text, cx, |shell, cx| {
            if gate(shell, "check usage limits", Features::USAGE, cx) {
                shell.go_to(Place::Usage, cx);
            }
        }));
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
        .with_child(col().pad_h(12.0).pad_bottom(8.0).with_child(top))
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

/// Takes the back gesture to stop picking. Returns whether it did.
pub(crate) fn back(shell: &mut Shell) -> bool {
    if shell.screens.drawer.picking.is_none() {
        return false;
    }
    stop(shell);
    true
}

/// The menu just slid out: it starts with the search cleared and nothing picked.
pub(crate) fn opened(shell: &mut Shell, cx: &mut Cx<'_>) {
    shell.screens.drawer.clear();
    shell.screens.drawer.picking = None;
    shell.screens.drawer.picked.clear();
    Session::prefetch_recent(cx, 4);
}
