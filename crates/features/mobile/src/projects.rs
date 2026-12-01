//! The list of a Patchwork's projects, each with its newest chat.
//!
//! A tap shows its chats and a long press opens its menu beside it; the button at the top left opens the app's menu, which holds the search,
//! and the plus starts a chat in no project.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::component::list::ListItem;
use gpui::prelude::FluentBuilder as _;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::v_flex;
use gpui::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Subscription, Styled as _, Window, div, px,
};
use patchwork_client::{RemoteProjectsStore, Session};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, theme};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::actions::{self, project_key};
use crate::compat;
use crate::hold::{Hold, Run, on_hold};
use crate::install;
use crate::overlay;
use crate::pull::{Pull, on_pull, pull_gap};
use crate::time::{now_ms, short_ms};
use crate::{MARK, count, empty_state, lead_button, list_head, list_row, mark, round_button};

/// What the list asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectsEvent {
    /// Show this project's chats, or with `None` the chats in no project.
    Open(Option<String>),
    /// Start a chat in this project, or with `None` in no project.
    New(Option<String>),
    /// Open the app's menu.
    Menu,
}

/// The project a chat is listed under: its own when the Patchwork has it, else none.
#[must_use]
pub fn project_of<'a>(chat: &'a Chat, projects: &RemoteProjectsStore) -> Option<&'a str> {
    chat.project_id
        .as_deref()
        .filter(|id| projects.find(id).is_some())
}

/// One row of the list: a project, or the chats in none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRow {
    /// The project's id; `None` for the chats in no project.
    pub id: Option<String>,
    /// The name shown.
    pub name: String,
    /// How many chats it has that are not archived.
    pub chats: usize,
    /// Those chats' ids.
    pub ids: Vec<String>,
    /// How many of them run a turn now.
    pub running: usize,
    /// The chat changed last, by title, and when, in milliseconds since the Unix epoch.
    pub latest: Option<(String, u64)>,
}

/// The rows the list shows: every project in sidebar order, then the chats in no project when
/// there are any. Archived chats are not counted.
#[must_use]
pub fn project_rows(projects: &RemoteProjectsStore, chats: &[Chat]) -> Vec<ProjectRow> {
    let row = |id: Option<&str>, name: &str| {
        let mine: Vec<_> = chats
            .iter()
            .filter(|c| c.archived_at.is_none() && project_of(c, projects) == id)
            .collect();
        ProjectRow {
            id: id.map(str::to_string),
            name: name.to_string(),
            chats: mine.len(),
            ids: mine.iter().map(|c| c.id.clone()).collect(),
            running: mine
                .iter()
                .filter(|c| c.status == ChatStatus::Running)
                .count(),
            latest: mine
                .iter()
                .max_by_key(|c| c.updated_at)
                .map(|c| (c.title.clone(), c.updated_at)),
        }
    };
    let mut rows: Vec<_> = projects
        .list
        .iter()
        .map(|p| row(Some(&p.id), &p.name))
        .collect();
    let loose = row(None, "Other chats");
    if loose.chats > 0 {
        rows.push(loose);
    }
    rows
}

/// The project list, drawn from [`Session`].
pub struct ProjectsScreen {
    /// The list's scroll position and pull to refresh.
    pull: Pull,
    /// Redraws the screen whenever the session or in-app updater changes.
    _subscriptions: [Subscription; 2],
}

impl std::fmt::Debug for ProjectsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectsScreen").finish_non_exhaustive()
    }
}

impl ProjectsScreen {
    /// Makes the list, which draws again whenever the session changes.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            pull: Pull::default(),
            _subscriptions: [
                cx.observe_global::<Session>(|_, cx| cx.notify()),
                install::observe(cx),
            ],
        }
    }
}

impl EventEmitter<ProjectsEvent> for ProjectsScreen {}

impl Render for ProjectsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let gap = pull_gap(&mut self.pull, &t, window);
        let session = Session::get(cx);
        let notice = session.connection.error.clone();
        let now = now_ms();
        let listed = project_rows(&session.projects, &session.chats.list);
        let lit_key = overlay::held(cx);
        let mut items = Vec::with_capacity(listed.len());
        for row in listed {
            items.push({
                let key = row.id.clone().unwrap_or_default();
                let live = row.running > 0;
                let time = match (&row.latest, live) {
                    (_, true) => "Now".to_string(),
                    (Some((_, at)), false) => short_ms(*at, now),
                    (None, false) => String::new(),
                };
                let preview = row.latest.as_ref().map_or_else(
                    || count(row.chats, "chat", "chats"),
                    |(title, _)| title.clone(),
                );
                let id = row.id;
                let lit = id
                    .as_deref()
                    .is_some_and(|id| lit_key.as_deref() == Some(project_key(id).as_str()));
                let item = ListItem::new(SharedString::from(format!("projects.project:{key}")))
                    .px_4()
                    .py_2p5()
                    .when(lit, |item| item.bg(crate::lit(&t)))
                    .child(list_row(
                        mark(IconName::FolderSimple, MARK, &t),
                        row.name.clone(),
                        time,
                        preview,
                        live,
                        &t,
                    ))
                    .on_click({
                        let id = id.clone();
                        cx.listener(move |_, _, _, cx| cx.emit(ProjectsEvent::Open(id.clone())))
                    });
                // A long press opens the project's menu beside the row, which stays lit
                // meanwhile. "Other chats" is no project, so it has no menu.
                let hold = id.map(|project| {
                    let (this, name) = (cx.entity().downgrade(), row.name.clone());
                    let hold: Hold = Rc::new(move |at, window, cx| {
                        let this = this.clone();
                        let chat_in = project.clone();
                        let new_chat: Run = Rc::new(move |_, cx| {
                            let _ = this.update(cx, |_, cx| {
                                cx.emit(ProjectsEvent::New(Some(chat_in.clone())));
                            });
                        });
                        actions::project_menu(project.clone(), &name, new_chat, at, window, cx);
                    });
                    on_hold(hold)
                });
                div().relative().child(item).children(hold)
            });
        }
        // Until the projects first arrive the list stays blank, not "No projects yet".
        let loaded = session.projects.loaded;
        let empty = (items.is_empty() && loaded).then(|| {
            empty_state(
                "No projects yet. Add a folder in Patchwork on your computer, or tap + to chat.",
                &t,
            )
        });
        let banner = compat::banner(&t, cx).map(|card| div().px_3().pt_3().pb_1().child(card));
        let notice = notice.map(|text| {
            div()
                .px_4()
                .py_3()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(text)
        });
        let menu = lead_button("projects.menu", true, &t, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProjectsEvent::Menu)));
        let new = round_button("projects.new", IconName::NotePencil, "New chat", &t, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProjectsEvent::New(None))));
        v_flex()
            .size_full()
            // The pull opens above the title, so the whole page slides down with the finger.
            .child(gap)
            .child(list_head(menu, None, vec![new], "Projects", &t))
            .child(
                div()
                    .id("projects")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .on_scroll(on_pull(
                        |this: &mut Self| &mut this.pull,
                        Session::reload,
                        cx,
                    ))
                    .child(
                        div()
                            .id("projects.rows")
                            .flex_1()
                            .min_h_0()
                            .track_scroll(self.pull.scroll())
                            .overflow_y_scroll()
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_h_full()
                                    .children(banner)
                                    .children(notice)
                                    .children(empty)
                                    .children(items),
                            ),
                    )
                    .vertical_scrollbar(self.pull.scroll()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{ProjectRow, project_rows};
    use patchwork_client::RemoteProjectsStore;
    use patchwork_protocol::app::ProjectInfo;
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};

    fn project(id: &str) -> ProjectInfo {
        ProjectInfo {
            id: id.into(),
            name: id.to_uppercase(),
            path: format!("/src/{id}"),
            position: 0,
            created_at: 0,
            exists: true,
        }
    }

    fn chat(id: &str, project: Option<&str>, status: ChatStatus) -> Chat {
        Chat {
            id: id.into(),
            project_id: project.map(str::to_string),
            title: id.into(),
            agent: "claude".into(),
            model: None,
            access_mode: AccessMode::default(),
            session_id: None,
            effort: None,
            status,
            position: 0,
            created_at: 0,
            updated_at: 0,
            archived_at: None,
            pinned: false,
            worktree_path: None,
            branch: None,
            checkpoint_ref: None,
        }
    }

    fn row(
        id: Option<&str>,
        name: &str,
        ids: &[&str],
        running: usize,
        latest: Option<&str>,
    ) -> ProjectRow {
        ProjectRow {
            id: id.map(str::to_string),
            name: name.into(),
            chats: ids.len(),
            ids: ids.iter().map(|id| (*id).to_string()).collect(),
            running,
            latest: latest.map(|title| (title.to_string(), 0)),
        }
    }

    #[test]
    fn counts_each_projects_chats_and_those_running() {
        let projects = RemoteProjectsStore {
            loaded: true,
            list: vec![project("a"), project("b")],
        };
        let chats = [
            chat("1", Some("a"), ChatStatus::Running),
            chat("2", Some("a"), ChatStatus::Idle),
            chat("3", Some("b"), ChatStatus::Idle),
        ];
        assert_eq!(
            project_rows(&projects, &chats),
            [
                row(Some("a"), "A", &["1", "2"], 1, Some("2")),
                row(Some("b"), "B", &["3"], 0, Some("3"))
            ]
        );
    }

    #[test]
    fn chats_in_no_known_project_come_last_and_archived_ones_are_left_out() {
        let projects = RemoteProjectsStore {
            loaded: true,
            list: vec![project("a")],
        };
        let mut archived = chat("4", None, ChatStatus::Idle);
        archived.archived_at = Some(1);
        let chats = [
            chat("1", None, ChatStatus::Idle),
            chat("2", Some("gone"), ChatStatus::Idle),
            archived,
        ];
        assert_eq!(
            project_rows(&projects, &chats),
            [
                row(Some("a"), "A", &[], 0, None),
                row(None, "Other chats", &["1", "2"], 0, Some("2"))
            ]
        );
    }

    #[test]
    fn no_other_chats_row_without_such_chats() {
        let projects = RemoteProjectsStore {
            loaded: true,
            list: vec![project("a")],
        };
        assert_eq!(
            project_rows(&projects, &[]),
            [row(Some("a"), "A", &[], 0, None)]
        );
    }
}
