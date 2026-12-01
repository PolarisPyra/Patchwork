//! The list of a Patchwork's projects, each with its newest chat. A tap shows its chats, the search
//! button at the top opens a field that filters them, and the plus starts a chat in no project.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::component::list::ListItem;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{h_flex, v_flex};
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Subscription,
    Styled as _, Window, div, px,
};
use patchwork_client::{RemoteProjectsStore, Session};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, theme};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::pull::{Pull, on_pull, pull_gap};
use crate::search::Search;
use crate::swipe::{Action, Run, Swipes};
use crate::time::{now_ms, short_ms};
use crate::{
    BUTTON_GAP, DOT, MARK, count, empty_state, mark, list_head, list_row, matches, round_button,
    search_button,
};

/// What the list asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectsEvent {
    /// Show this project's chats, or with `None` the chats in no project.
    Open(Option<String>),
    /// Start a chat in no project.
    New,
    /// Show the approvals waiting.
    ShowApprovals,
    /// Show the settings.
    ShowSettings,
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
    /// The search pill, which filters the list by name.
    search: Search,
    /// The list's scroll position and pull to refresh.
    pull: Pull,
    /// The row swiped open to show Archive and Delete.
    swipes: Swipes,
    /// Redraws the screen whenever the session changes, and as the search is typed in.
    _subscriptions: [Subscription; 2],
}

impl std::fmt::Debug for ProjectsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectsScreen")
            .field("search", &self.search)
            .finish_non_exhaustive()
    }
}

impl ProjectsScreen {
    /// Makes the list, which draws again whenever the session changes.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let (search, typed) = Search::new("Search projects", search_of, window, cx);
        Self {
            search,
            pull: Pull::default(),
            swipes: Swipes::default(),
            _subscriptions: [cx.observe_global::<Session>(|_, cx| cx.notify()), typed],
        }
    }
}

impl EventEmitter<ProjectsEvent> for ProjectsScreen {}

impl Focusable for ProjectsScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

/// The search in `screen`.
fn search_of(screen: &mut ProjectsScreen) -> &mut Search {
    &mut screen.search
}

impl Render for ProjectsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let gap = pull_gap(&mut self.pull, &t, window);
        let session = Session::get(cx);
        let waiting = session.approvals.list.len();
        let notice = session.connection.error.clone();
        let now = now_ms();
        let query = self.search.query(cx);
        let listed = project_rows(&session.projects, &session.chats.list)
            .into_iter()
            .filter(|row| matches(&row.name, &query))
            .collect::<Vec<_>>();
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
                let key = SharedString::from(format!("projects.project:{key}"));
                // A tap on a row swiped open shuts it, and opens nothing.
                let open: Run = {
                    let (this, id) = (cx.entity().downgrade(), id.clone());
                    Rc::new(move |window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if !this.swipes.shut(window) {
                                cx.emit(ProjectsEvent::Open(id.clone()));
                            }
                        });
                    })
                };
                let item = ListItem::new(key.clone())
                    .px_4()
                    .py_2p5()
                    .child(list_row(
                        mark(IconName::FolderSimple, MARK, &t),
                        row.name,
                        time,
                        preview,
                        live,
                        &t,
                    ))
                    .on_click({
                        let open = Rc::clone(&open);
                        move |_, window, cx| open(window, cx)
                    });
                // Archive puts every chat in the row away. Delete removes a project from Patchwork
                // with its chats, its folder staying on the computer; on "Other chats", which is
                // no project, it deletes those chats.
                let archive = row.ids.clone();
                let delete = (id.clone(), row.ids);
                let actions = vec![
                    Action::archive(move |_, cx| {
                        for chat in &archive {
                            Session::archive_chat(chat.clone(), cx);
                        }
                    }),
                    Action::delete(move |_, cx| match &delete {
                        (Some(project), _) => Session::remove_project(project.clone(), cx),
                        (None, chats) => {
                            for chat in chats {
                                Session::delete_chat(chat.clone(), cx);
                            }
                        }
                    }),
                ];
                self.swipes.row(key, item, actions, open, &t, window, cx)
            });
        }
        // Until the projects first arrive the list stays blank, not "No projects yet".
        let loaded = session.projects.loaded;
        let empty = (items.is_empty() && loaded).then(|| {
            empty_state(
                if query.is_empty() {
                    "No projects yet"
                } else {
                    "No projects match"
                },
                &t,
            )
        });
        let notice = notice.map(|text| {
            div()
                .px_4()
                .py_3()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(text)
        });
        // The bell opens the approvals; a dot on it says some are waiting.
        let badge = (waiting > 0).then(|| {
            div()
                .absolute()
                .top(px(2.))
                .right(px(2.))
                .size(px(DOT + 4.))
                .rounded_full()
                .border_2()
                .border_color(t.bg_app)
                .bg(t.accent)
        });
        let bell = div()
            .relative()
            .child(
                round_button("projects.approvals", IconName::Bell, "Approvals", &t, cx)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ProjectsEvent::ShowApprovals))),
            )
            .children(badge);
        let gear = round_button("projects.settings", IconName::GearSix, "Settings", &t, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProjectsEvent::ShowSettings)));
        let left = h_flex().gap(px(BUTTON_GAP)).child(gear).child(bell);
        let search = self.search.pill("projects.search", window, &t, cx);
        let find = search_button("projects.find", self.search.is_open(), &t, cx).on_click(
            cx.listener(|this, _, window, cx| {
                this.search.toggle(window, cx);
                cx.notify();
            }),
        );
        let new = round_button("projects.new", IconName::Plus, "New chat", &t, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ProjectsEvent::New)));
        v_flex()
            .size_full()
            // The pull opens above the title, so the whole page slides down with the finger.
            .child(gap)
            .child(list_head(
                left,
                Some(search),
                vec![find, new],
                "Projects",
                &t,
            ))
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
