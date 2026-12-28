//! The app's menu: search, the places, and the chats running, pinned and recent.

use std::collections::{HashMap, HashSet};

use gpui::App;
use loom_core::Element;
use patchwork_client::{Features, Session};
use patchwork_domain::projects::ProjectSort;
use patchwork_ui::{Theme, fs_md, fs_sm, radius, radius_lg, theme};
use crate::shared::lists::{self, groups, search_chats};
use crate::shared::time::{ago_ms, now_ms};
use crate::shared::prefs::MobilePrefs;
use crate::shared::{CHECK, DEV_BUILD, RowStatus, TOUCH, matches, title_of};
use patchwork_protocol::chats::Chat;

use crate::screens::chat::gate;
use crate::screens::chats::actions;
use crate::screens::chats::rows::{approval_counts, row_title};
use crate::shell::{Place, Shell};
use crate::ui::{
    Cx, Ui as _, col, icon, icon_button, picked_haptic, row, scroll, selection_bar, spacer, text,
};

/// The height of one row in the menu.
const ROW: f32 = TOUCH;
const HEADING: f32 = TOUCH;
const THREAD: f32 = TOUCH;
/// The height of the New chat button in the footer, below the row height so it sits light.
const NEW_CHAT: f32 = 36.0;
/// The width of a chat row's trailing time or count.
const TRAILING: f32 = 36.0;
/// The width of a heading's caret, or its check while picking.
const MARK: f32 = CHECK;
/// The most rows that fade in at once, as when picking ends and every project's chats return.
const ARRIVING: f32 = 64.0;

/// What the menu keeps between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    /// The text typed in the search field.
    query: String,
    /// Bumped to put `query` into the field.
    seq: u64,
    /// Whether the unassigned chats are folded away.
    chats_folded: bool,
    /// Whether the project groups are folded away.
    projects_folded: bool,
    /// The projects whose chats a tap on their heading folded away.
    folded: HashSet<Option<String>>,
    folded_folders: HashSet<String>,
    /// What is being picked, while picking.
    picking: Option<Pick>,
    /// The chats or projects picked.
    picked: HashSet<String>,
    /// The projects folded before picking projects folded them all, to fold back to after.
    folded_before: Option<HashSet<Option<String>>>,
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

    /// Folds every project in `projects`, keeping how they were folded until `unfold_all`.
    fn fold_all(&mut self, projects: impl IntoIterator<Item = String>) {
        if self.folded_before.is_none() {
            self.folded_before = Some(self.folded.clone());
        }
        self.folded.extend(projects.into_iter().map(Some));
    }

    /// Folds the projects back to how they were before `fold_all`.
    fn unfold_all(&mut self) {
        if let Some(folded) = self.folded_before.take() {
            self.folded = folded;
        }
    }

    fn stop_picking(&mut self) {
        self.picking = None;
        self.picked.clear();
        self.unfold_all();
    }

    fn fold_folder(&mut self, folder: String) {
        if !self.folded_folders.remove(&folder) {
            self.folded_folders.insert(folder);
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
        .fg(t.text_subtle)
        .lines(1)
        .pad_h(12.0)
        .pad_top(12.0)
        .pad_bottom(4.0)
}

fn section_heading(
    key: &str,
    title: &str,
    toggle: fn(&mut Shell),
    folded: bool,
    t: &Theme,
) -> Element {
    let word = title.to_lowercase();
    let label = if folded {
        format!("Expand {word}")
    } else {
        format!("Collapse {word}")
    };
    row()
        .with_key(key)
        .h(HEADING)
        .pad_h(12.0)
        .gap(4.0)
        .label(&label)
        .with_child(
            icon(
                if folded { "caret-right" } else { "caret-down" },
                12.0,
                t.text_muted,
            )
            .label(if folded { "Collapsed" } else { "Expanded" }),
        )
        .with_child(
            text(title.to_uppercase())
                .size(fs_sm())
                .bold()
                .fg(t.text_subtle)
                .lines(1)
                .grow(1.0),
        )
        .tap(move |shell, _| toggle(shell))
}

fn chats_heading(folded: bool, t: &Theme) -> Element {
    section_heading(
        "chats-heading",
        "CHATS",
        |shell| {
            shell.screens.drawer.chats_folded = !shell.screens.drawer.chats_folded;
            shell.refresh();
        },
        folded,
        t,
    )
}

fn projects_heading(
    folded: bool,
    picking: bool,
    sort: ProjectSort,
    t: &Theme,
    cx: &App,
) -> Element {
    let label = if folded {
        "Expand projects"
    } else {
        "Collapse projects"
    };
    let left = row()
        .h(HEADING)
        .pad_left(12.0)
        .pad_right(8.0)
        .gap(4.0)
        .grow(1.0)
        .label(label)
        .with_child(
            icon(
                if folded { "caret-right" } else { "caret-down" },
                12.0,
                t.text_muted,
            )
            .label(if folded { "Collapsed" } else { "Expanded" }),
        )
        .with_child(
            text("PROJECTS")
                .size(fs_sm())
                .bold()
                .fg(t.text_subtle)
                .lines(1)
                .grow(1.0),
        )
        .tap(|shell, _| {
            shell.screens.drawer.projects_folded = !shell.screens.drawer.projects_folded;
            shell.refresh();
        });
    let mut item = row()
        .with_key("projects-heading")
        .h(HEADING)
        .with_child(left);
    if !picking {
        let tint = if sort == ProjectSort::Manual {
            t.text_muted
        } else {
            t.text
        };
        item = item.with_child(icon_button(
            "sort-ascending",
            "Sort projects",
            tint,
            cx,
            |shell, cx| {
                actions::project_sort_menu(shell, cx);
            },
        ));
    }
    item
}

/// A row of the menu, `ROW` tall with rounded corners.
fn menu_row(key: String, t: &Theme) -> Element {
    row()
        .with_key(key)
        .h(ROW)
        .pad_h(12.0)
        .radius(radius_lg())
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
    let status = RowStatus::of(chat, waiting, open);
    let section = match kind {
        Kind::Listed => "chat",
        Kind::Found => "found",
    };
    let trailing = row().w(TRAILING).justify("end").with_child(
        text(ago_ms(chat.updated_at, now))
            .size(fs_sm())
            .fg(if open { t.text_muted } else { t.text_subtle })
            .lines(1),
    );
    let mut item = menu_row(format!("{section}:{}", chat.id), t)
        .h(match kind {
            Kind::Listed => THREAD,
            Kind::Found => ROW,
        })
        .gap(match (kind, picked) {
            (Kind::Listed, None) => 6.0,
            _ => 12.0,
        });
    if let Some(on) = picked {
        item = item.with_child(check(on, t));
    }
    if chat.pinned {
        item = item.with_child(icon("push-pin-fill", 14.0, t.text_muted));
    }
    item = item.with_child(row_title(
        title_of(chat),
        status,
        if open { t.text } else { t.text_muted },
        false,
        t,
    ));
    if let Some(label) = super::chats::rows::draft_label(chat, t) {
        item = item.with_child(label);
    }
    item = item.with_child(trailing);
    let (tap, hold) = (chat.id.clone(), chat.id.clone());
    let item = if picked.is_some() {
        item.tap(move |shell, cx| toggle(shell, Pick::Chats, &tap, cx))
    } else {
        item.tap(move |shell, cx| shell.go_to(Place::OpenChat(tap.clone()), cx))
    };
    item.long_press(move |shell, cx| toggle(shell, Pick::Chats, &hold, cx))
}

/// The check of a row while picking `on` or not.
fn check(on: bool, t: &Theme) -> Element {
    let (glyph, tint) = if on {
        ("check-circle-fill", t.accent)
    } else {
        ("circle", t.text_subtle)
    };
    icon(glyph, CHECK, tint).prop("appear", true).label(if on {
        "Selected"
    } else {
        "Not selected"
    })
}

/// The ids of the chats or projects, by `pick`, the menu shows now.
fn shown_ids(state: &State, pick: Pick, cx: &App) -> Vec<String> {
    let session = Session::get(cx);
    let query = state.query.trim();
    if pick == Pick::Projects {
        if state.projects_folded && query.is_empty() {
            return Vec::new();
        }
        return session
            .projects
            .list
            .iter()
            .filter(|project| {
                project.archived_at.is_none() && (query.is_empty() || matches(&project.name, query))
            })
            .map(|project| project.id.clone())
            .collect();
    }
    if !query.is_empty() {
        return search_chats(&session.chats.list, query)
            .into_iter()
            .map(|chat| chat.id.clone())
            .collect();
    }
    let parts = groups(
        &session.chats.list,
        &session.projects.list,
        MobilePrefs::get(cx).project_sort,
    );
    let mut ids: Vec<String> = if state.chats_folded {
        Vec::new()
    } else {
        parts.chats.iter().map(|chat| chat.id.clone()).collect()
    };
    if !state.projects_folded {
        for group in &parts.projects {
            let id = &group.key;
            if !state.folded.contains(id) {
                let folder_ids: HashSet<&str> = id
                    .as_deref()
                    .and_then(|pid| session.projects.find(pid))
                    .map(|p| p.folders.iter().map(|f| f.id.as_str()).collect())
                    .unwrap_or_default();
                ids.extend(
                    group
                        .chats
                        .iter()
                        .filter(|chat| {
                            chat.folder_id
                                .as_deref()
                                .filter(|fid| folder_ids.contains(*fid))
                                .is_none_or(|fid| !state.folded_folders.contains(fid))
                        })
                        .map(|chat| chat.id.clone()),
                );
            }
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
            .filter(|project| project.archived_at.is_none() && state.picked.contains(&project.id))
            .map(|project| project.id.clone())
            .collect(),
    }
}

/// Whether `id` is picked while picking `pick`; `None` when not picking `pick`.
fn picked(state: &State, pick: Pick, id: &str) -> Option<bool> {
    (state.picking == Some(pick)).then(|| state.picked.contains(id))
}

/// Picks `id`, or drops it when picked, starting to pick `pick` if not yet.
fn toggle(shell: &mut Shell, pick: Pick, id: &str, cx: &App) {
    let state = &mut shell.screens.drawer;
    picked_haptic(state.picking == Some(pick), cx);
    if state.picking != Some(pick) {
        state.stop_picking();
        state.picking = Some(pick);
        if pick == Pick::Projects {
            let projects = Session::get(cx)
                .projects
                .list
                .iter()
                .filter(|p| p.archived_at.is_none())
                .map(|p| p.id.clone());
            state.fold_all(projects);
        }
    }
    if !state.picked.remove(id) {
        state.picked.insert(id.to_string());
    }
    shell.refresh();
}

/// Stops picking.
fn stop(shell: &mut Shell) {
    shell.screens.drawer.stop_picking();
    shell.refresh();
}

/// The bar while picking: pin or unpin, archive and delete chats, or remove projects.
fn picking_bar(pick: Pick, all: bool, pinned: bool, cx: &App) -> Element {
    let t = theme(cx);
    let actions = match pick {
        Pick::Chats => vec![
            icon_button(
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
            ),
            icon_button("archive", "Archive", t.text, cx, |shell, cx| {
                let ids = picked_ids(&shell.screens.drawer, cx);
                if !ids.is_empty() {
                    actions::archive_many(shell, ids, cx);
                    stop(shell);
                }
            }),
            icon_button("trash", "Delete", t.danger, cx, |shell, cx| {
                let ids = picked_ids(&shell.screens.drawer, cx);
                actions::confirm_delete_many(shell, ids, cx, stop);
            }),
        ],
        Pick::Projects => vec![
            icon_button(
                if pinned { "push-pin-slash" } else { "push-pin" },
                if pinned { "Unpin" } else { "Pin" },
                t.text,
                cx,
                move |shell, cx| {
                    let ids = picked_ids(&shell.screens.drawer, cx);
                    if !ids.is_empty() {
                        actions::pin_projects(shell, &ids, !pinned, cx);
                        stop(shell);
                    }
                },
            ),
            icon_button("archive", "Archive", t.text, cx, |shell, cx| {
                let ids = picked_ids(&shell.screens.drawer, cx);
                if !ids.is_empty() {
                    actions::archive_projects(shell, ids, cx);
                    stop(shell);
                }
            }),
            icon_button("trash", "Remove", t.danger, cx, |shell, cx| {
                let ids = picked_ids(&shell.screens.drawer, cx);
                actions::confirm_remove_many(shell, ids, cx, stop);
            }),
        ],
    };
    selection_bar(
        TOUCH,
        all,
        stop,
        move |shell, all, cx| {
            let ids = if all {
                shown_ids(&shell.screens.drawer, pick, cx)
                    .into_iter()
                    .collect()
            } else {
                HashSet::new()
            };
            shell.screens.drawer.picked = ids;
        },
        actions,
        cx,
    )
}

/// Project `project`'s heading over its threads, `folded` or not, with its check while
/// `picked`; a tap folds them away or lists them again, or while picking ticks it.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument controls one visual aspect of the heading"
)]
fn project_heading(
    project: Option<String>,
    name: &str,
    pinned: bool,
    folded: bool,
    status: RowStatus,
    picked: Option<bool>,
    gap_top: f32,
    t: &Theme,
) -> Element {
    let slug = project.as_deref().unwrap_or_default().to_string();
    let key = format!("project:{slug}");
    let mark = match picked {
        Some(on) => check(on, t),
        None => icon(
            if folded { "caret-right" } else { "caret-down" },
            12.0,
            t.text_muted,
        )
        .label(if folded { "Collapsed" } else { "Expanded" }),
    };
    let mark = row().w(MARK).justify("center").with_child(mark);
    let quiet = folded && picked.is_none();
    let title = row_title(
        name,
        if quiet { status } else { RowStatus::Idle },
        if quiet { t.text_muted } else { t.text },
        true,
        t,
    );
    let mut left = row()
        .h(HEADING)
        .pad_left(12.0)
        .pad_right(8.0)
        .radius(radius_lg())
        .press(t.bg_hover)
        .gap(4.0)
        .grow(1.0)
        .with_child(mark);
    if pinned && picked.is_none() {
        left = left.with_child(icon("push-pin-fill", 13.0, t.text_muted));
    }
    let left = left.with_child(title);
    let left = if let Some(id) = project.clone() {
        if picked.is_some() {
            let tap = id.clone();
            left.tap(move |shell, cx| toggle(shell, Pick::Projects, &tap, cx))
                .long_press(move |shell, cx| toggle(shell, Pick::Projects, &id, cx))
        } else {
            let fold = Some(id.clone());
            left.long_press(move |shell, cx| toggle(shell, Pick::Projects, &id, cx))
                .tap(move |shell, _| {
                    shell.screens.drawer.fold(fold.clone());
                    shell.refresh();
                })
        }
    } else {
        left.tap(move |shell, _| {
            shell.screens.drawer.fold(None);
            shell.refresh();
        })
    };
    let mut item = row().with_key(key).h(HEADING).with_child(left);
    if picked.is_none()
        && let Some(id) = project
    {
        item = item.with_child(
            row()
                .with_key(format!("project-new:{id}"))
                .w(ROW)
                .h(HEADING)
                .justify("center")
                .radius(radius_lg())
                .press(t.bg_hover)
                .label(&format!("New task in {name}"))
                .with_child(icon("plus", 16.0, t.text_muted))
                .tap(move |shell, cx| shell.go_to(Place::NewChat(Some(id.clone()), None), cx)),
        );
    }
    if gap_top > 0.0 {
        col()
            .with_key(format!("project-gap:{slug}"))
            .pad_top(gap_top)
            .with_child(item)
    } else {
        item
    }
}

fn folder_heading(
    project_id: String,
    folder_id: &str,
    name: &str,
    folded: bool,
    status: RowStatus,
    t: &Theme,
) -> Element {
    let toggle_id = folder_id.to_string();
    let new_project = project_id;
    let new_folder = folder_id.to_string();
    let title = row_title(
        name,
        if folded { status } else { RowStatus::Idle },
        t.text_muted,
        false,
        t,
    );
    let left = row()
        .h(HEADING)
        .pad_left(24.0)
        .pad_right(8.0)
        .radius(radius_lg())
        .press(t.bg_hover)
        .gap(4.0)
        .grow(1.0)
        .with_child(
            row().w(MARK).justify("center").with_child(
                icon(
                    if folded { "caret-right" } else { "caret-down" },
                    12.0,
                    t.text_muted,
                )
                .label(if folded { "Collapsed" } else { "Expanded" }),
            ),
        )
        .with_child(icon("folder-simple", 14.0, t.text_muted))
        .with_child(title)
        .tap(move |shell, _| {
            shell.screens.drawer.fold_folder(toggle_id.clone());
            shell.refresh();
        });
    row()
        .with_key(format!("folder:{folder_id}"))
        .h(HEADING)
        .with_child(left)
        .with_child(
            row()
                .with_key(format!("folder-new:{folder_id}"))
                .w(ROW)
                .h(HEADING)
                .justify("center")
                .radius(radius_lg())
                .press(t.bg_hover)
                .label(&format!("New task in {name}"))
                .with_child(icon("plus", 16.0, t.text_muted))
                .tap(move |shell, cx| {
                    shell.go_to(
                        Place::NewChat(Some(new_project.clone()), Some(new_folder.clone())),
                        cx,
                    );
                }),
        )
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
        item.tap(move |shell, cx| toggle(shell, Pick::Projects, &tap, cx))
    } else {
        item.tap(move |shell, cx| shell.go_to(Place::OpenProject(Some(tap.clone())), cx))
    };
    item.long_press(move |shell, cx| toggle(shell, Pick::Projects, &id, cx))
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
        .count()
        + session
            .projects
            .list
            .iter()
            .filter(|project| project.archived_at.is_some())
            .count();
    let now = now_ms();
    let mut body = vec![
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
            let ids: Vec<String> = lists::archived(&Session::get(cx).chats.list)
                .into_iter()
                .map(|chat| chat.id.clone())
                .collect();
            actions::archive_menu(shell, &ids, cx);
        }),
    ];
    let project_sort = MobilePrefs::get(cx).project_sort;
    let parts = groups(&session.chats.list, &session.projects.list, project_sort);
    let row_of = |chat: &Chat| {
        let count = pending.get(&chat.id).copied().unwrap_or(0);
        let lit = open == Some(chat.id.as_str());
        let on = picked(state, Pick::Chats, &chat.id);
        chat_row(Kind::Listed, chat, lit, on, count, now, t)
    };
    let projects_only = state.picking == Some(Pick::Projects);
    if !parts.chats.is_empty() && !projects_only {
        body.push(chats_heading(state.chats_folded, t));
        if !state.chats_folded {
            body.extend(parts.chats.iter().map(|chat| row_of(chat)));
        }
    }
    if !parts.projects.is_empty() {
        body.push(projects_heading(
            state.projects_folded,
            state.picking.is_some(),
            project_sort,
            t,
            cx,
        ));
        if !state.projects_folded {
            let has_pinned = parts.projects.iter().any(|g| g.pinned);
            for (group_ix, group) in parts.projects.iter().enumerate() {
                let id = &group.key;
                let folded = state.folded.contains(id);
                let on = id
                    .as_deref()
                    .and_then(|id| picked(state, Pick::Projects, id));
                let group_status = if folded {
                    RowStatus::highest(group.chats.iter().map(|chat| {
                        let count = pending.get(&chat.id).copied().unwrap_or(0);
                        RowStatus::of(chat, count, open == Some(chat.id.as_str()))
                    }))
                } else {
                    RowStatus::Idle
                };
                let first_unpinned = has_pinned
                    && !group.pinned
                    && group_ix > 0
                    && parts.projects[group_ix - 1].pinned;
                let gap_top = if first_unpinned {
                    12.0
                } else if group_ix > 0 {
                    8.0
                } else {
                    0.0
                };
                body.push(project_heading(
                    id.clone(),
                    &group.name,
                    group.pinned,
                    folded,
                    group_status,
                    on,
                    gap_top,
                    t,
                ));
                if !folded {
                    let folders = id
                        .as_deref()
                        .and_then(|pid| session.projects.find(pid))
                        .map(|p| p.folders.as_slice())
                        .unwrap_or_default();
                    let folder_ids: HashSet<&str> = folders.iter().map(|f| f.id.as_str()).collect();
                    if let Some(pid) = id {
                        for folder in folders {
                            let f_folded = state.folded_folders.contains(&folder.id);
                            let f_chats: Vec<&Chat> = group
                                .chats
                                .iter()
                                .copied()
                                .filter(|c| c.folder_id.as_deref() == Some(folder.id.as_str()))
                                .collect();
                            let f_status = if f_folded {
                                RowStatus::highest(f_chats.iter().map(|chat| {
                                    let count = pending.get(&chat.id).copied().unwrap_or(0);
                                    RowStatus::of(chat, count, open == Some(chat.id.as_str()))
                                }))
                            } else {
                                RowStatus::Idle
                            };
                            body.push(folder_heading(
                                pid.clone(),
                                &folder.id,
                                &folder.name,
                                f_folded,
                                f_status,
                                t,
                            ));
                            if !f_folded {
                                body.extend(f_chats.into_iter().map(|chat| {
                                    col()
                                        .with_key(format!("folder-chat:{}", chat.id))
                                        .pad_left(12.0)
                                        .with_child(row_of(chat))
                                }));
                            }
                        }
                    }
                    body.extend(
                        group
                            .chats
                            .iter()
                            .filter(|chat| {
                                chat.folder_id
                                    .as_deref()
                                    .is_none_or(|fid| !folder_ids.contains(fid))
                            })
                            .map(|chat| row_of(chat)),
                    );
                }
            }
        }
    }
    if parts.chats.is_empty() && parts.projects.is_empty() {
        body.push(if session.projects.loaded {
            note("Your chats show here once you start one.", t)
        } else {
            crate::screens::chats::rows::placeholder_rows(t)
        });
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
        .filter(|project| project.archived_at.is_none() && matches(&project.name, query))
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
        let picked = picked_ids(state, cx);
        let pinned = match pick {
            Pick::Chats => actions::all_pinned(&picked, cx),
            Pick::Projects => actions::all_projects_pinned(&picked, cx),
        };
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
        .pad_left(4.0)
        .pad_right(12.0)
        .pad_v(8.0)
        .gap(4.0)
        .align("center")
        .with_child(icon_button(
            "gear-six",
            "Settings",
            t.text,
            cx,
            |shell, cx| {
                shell.go_to(Place::Settings, cx);
            },
        ))
        .with_child(icon_button(
            "chart-bar",
            "Usage",
            t.text,
            cx,
            |shell, cx| {
                if gate(shell, "check usage limits", Features::USAGE, cx) {
                    shell.go_to(Place::Usage, cx);
                }
            },
        ));
    if DEV_BUILD {
        footer = footer.with_child(text("Dev").size(fs_sm()).fg(t.text_muted));
    }
    footer = footer.with_child(spacer()).with_child(
        row()
            .h(NEW_CHAT)
            .pad_left(10.0)
            .pad_right(12.0)
            .gap(6.0)
            .align("center")
            .radius(radius())
            .bg(t.text)
            .press(t.text_muted)
            .label("New chat")
            .with_child(icon("plus", 16.0, t.bg_app))
            .with_child(text("New chat").size(fs_sm()).bold().fg(t.bg_app))
            .tap(|shell, cx| shell.go_to(Place::NewChat(None, None), cx)),
    );
    col()
        .pad_top(12.0)
        .with_child(col().pad_h(12.0).pad_bottom(8.0).with_child(top))
        .with_child(
            scroll().with_child(
                col()
                    .pad_h(4.0)
                    .pad_bottom(8.0)
                    .gap(2.0)
                    .prop("animate_rows", ARRIVING)
                    .with_children(body),
            ),
        )
        .with_child(col().h(1.0).bg(t.border))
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
    shell.screens.drawer.stop_picking();
    Session::load_projects(cx);
    Session::prefetch_recent(cx, 4);
}
