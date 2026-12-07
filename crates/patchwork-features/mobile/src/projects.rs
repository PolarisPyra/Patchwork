//! The list of a Patchwork's projects, each with its newest chat.
//!
//! A tap shows its chats and a long press opens its menu beside it; the button at the top left opens the app's menu, which holds the search,
//! and the plus starts a chat in no project.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::rc::Rc;

use gpui::component::list::ListItem;
use gpui::prelude::FluentBuilder as _;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::v_flex;
use gpui::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Subscription, Styled as _, Window, div, px,
};
use patchwork_client::{PendingApproval, RemoteProjectsStore, Session};
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{fs_sm, theme};
use patchwork_protocol::app::{ProjectInfo, ServerInfo};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::chats::approval_counts;
use crate::shared::actions::{self, project_key};
use crate::shared::compat;
use crate::shared::hold::{Hold, Run, on_hold};
use crate::shared::install;
use crate::shared::overlay;
use crate::shared::pull::{Pull, on_pull, pull_gap};
use crate::shared::time::{ago_ms, now_ms};
use crate::shared::{
    MARK, RowStatus, count, empty_state, lead_button, list_head, list_row, mark, round_button,
    row_title,
};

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
/// there are any. Archived chats and agents' runs are not counted.
#[must_use]
pub fn project_rows(projects: &RemoteProjectsStore, chats: &[Chat]) -> Vec<ProjectRow> {
    let mut rows: Vec<_> = projects
        .list
        .iter()
        .map(|p| ProjectRow {
            id: Some(p.id.clone()),
            name: p.name.clone(),
            chats: 0,
            ids: Vec::new(),
            running: 0,
            latest: None,
        })
        .collect();
    let mut indexes: HashMap<&str, Vec<usize>> = HashMap::new();
    for (ix, project) in projects.list.iter().enumerate() {
        indexes.entry(&project.id).or_default().push(ix);
    }
    let mut loose = ProjectRow {
        id: None,
        name: "Other chats".into(),
        chats: 0,
        ids: Vec::new(),
        running: 0,
        latest: None,
    };
    let add = |row: &mut ProjectRow, chat: &Chat| {
        row.chats += 1;
        row.ids.push(chat.id.clone());
        row.running += usize::from(chat.status == ChatStatus::Running);
        if row
            .latest
            .as_ref()
            .is_none_or(|(_, at)| chat.updated_at >= *at)
        {
            row.latest = Some((chat.title.clone(), chat.updated_at));
        }
    };
    let listed = |chat: &&Chat| chat.archived_at.is_none();
    for chat in chats.iter().filter(listed) {
        if let Some(indices) = chat.project_id.as_deref().and_then(|id| indexes.get(id)) {
            for &ix in indices {
                add(&mut rows[ix], chat);
            }
        } else {
            add(&mut loose, chat);
        }
    }
    if loose.chats > 0 {
        rows.push(loose);
    }
    rows
}

/// The project list, drawn from [`Session`].
pub struct ProjectsScreen {
    /// The list's scroll position and pull to refresh.
    pull: Pull,
    session: ProjectsSession,
    /// Redraws the screen whenever the session or in-app updater changes.
    _subscriptions: [Subscription; 2],
}

#[derive(Default)]
struct ProjectsSession {
    projects: Vec<ProjectInfo>,
    chats: Vec<Chat>,
    approvals: Vec<PendingApproval>,
    loaded: bool,
    error: Option<String>,
    server: Option<ServerInfo>,
}

impl ProjectsSession {
    fn refresh(&mut self, session: &Session) -> bool {
        fn update<T: Clone + PartialEq>(current: &mut T, next: &T) -> bool {
            if current == next {
                return false;
            }
            current.clone_from(next);
            true
        }
        update(&mut self.projects, &session.projects.list)
            | update(&mut self.chats, &session.chats.list)
            | update(&mut self.approvals, &session.approvals.list)
            | update(&mut self.loaded, &session.projects.loaded)
            | update(&mut self.error, &session.connection.error)
            | update(&mut self.server, &session.server)
    }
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
        let mut session = ProjectsSession::default();
        session.refresh(Session::get(cx));
        Self {
            pull: Pull::default(),
            session,
            _subscriptions: [
                cx.observe_global::<Session>(|this, cx| {
                    if this.session.refresh(Session::get(cx)) {
                        cx.notify();
                    }
                }),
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
        let pending = approval_counts(&session.approvals.list);
        let by_id: HashMap<&str, &Chat> = session
            .chats
            .list
            .iter()
            .map(|chat| (chat.id.as_str(), chat))
            .collect();
        let lit_key = overlay::held(cx);
        let mut items = Vec::with_capacity(listed.len());
        for row in listed {
            items.push({
                let key = row.id.clone().unwrap_or_default();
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
                let id = row.id;
                let lit = id
                    .as_deref()
                    .is_some_and(|id| lit_key.as_deref() == Some(project_key(id).as_str()));
                let title = row_title(
                    SharedString::from(format!("projects.working:{key}")),
                    row.name.clone(),
                    status,
                    t.text,
                    true,
                    &t,
                    cx,
                );
                let item = ListItem::new(SharedString::from(format!("projects.project:{key}")))
                    .px_4()
                    .py_2p5()
                    .when(lit, |item| item.bg(crate::shared::lit(&t)))
                    .child(list_row(
                        mark(IconName::FolderSimple, MARK, &t),
                        title,
                        time,
                        preview,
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
