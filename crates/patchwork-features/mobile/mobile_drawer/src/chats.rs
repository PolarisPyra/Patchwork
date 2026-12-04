//! The chats in one project, pinned ones first, then newest first as the Patchwork orders them.
//!
//! A tap opens one and a long press opens its menu beside it; the search button at the top opens a field
//! that filters them, and the plus starts another in the project.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui::component::list::ListItem;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{h_flex, v_flex};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Subscription, Styled as _, Window, div, px,
};
use patchwork_client::{PendingApproval, Session};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_xs, tabular_figures, theme};
use patchwork_protocol::app::ProjectInfo;
use patchwork_protocol::chats::{Chat, ChatStatus};

use patchwork_mobile_shared::actions::{self, chat_key, title_of};
use patchwork_mobile_shared::overlay;
use patchwork_mobile_shared::hold::{Hold, on_hold};
use patchwork_mobile_shared::pull::{Pull, on_pull, pull_gap};
use crate::search::Search;
use patchwork_mobile_shared::time::{now_ms, short_ms};
use patchwork_mobile_shared::{
    MARK, agent_name, empty_state, lead_button, list_head, list_row, mark, round_button,
    search_button,
};

/// How many chats at the top of a project's list fetch their messages when the list opens.
const PREFETCH: usize = 6;

fn belongs_to_project(
    chat_project: Option<&str>,
    project: Option<&str>,
    projects: &HashSet<&str>,
) -> bool {
    let actual = chat_project.filter(|id| projects.contains(id));
    actual == project
}

fn title_matches(title: &str, query: &str) -> bool {
    query.is_empty() || title.to_lowercase().contains(query)
}

/// What the list asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatsEvent {
    /// Open this chat.
    Open(String),
    /// Start a chat in this project, or with `None` in no project.
    New(Option<String>),
    /// Go back to the project list.
    Back,
    /// Open the app's menu, when the list is the first screen.
    Menu,
}

/// One project's chats, drawn from [`Session`].
pub struct ChatsScreen {
    /// The project shown; `None` for the chats in no project.
    project: Option<String>,
    /// The search pill, which filters the chats by title.
    search: Search,
    /// The list's scroll position and pull to refresh.
    pull: Pull,
    /// Whether the list is the first screen, so its top left opens the menu, not goes back.
    menu: bool,
    session: ChatsSession,
    /// Redraws the screen whenever the session changes, and as the search is typed in.
    _subscriptions: [Subscription; 2],
}

#[derive(Default)]
struct ChatsSession {
    chats: Vec<Chat>,
    projects: Vec<ProjectInfo>,
    approvals: Vec<PendingApproval>,
}

impl ChatsSession {
    fn refresh(&mut self, session: &Session) -> bool {
        fn update<T: Clone + PartialEq>(current: &mut T, next: &T) -> bool {
            if current == next {
                return false;
            }
            current.clone_from(next);
            true
        }
        update(&mut self.chats, &session.chats.list)
            | update(&mut self.projects, &session.projects.list)
            | update(&mut self.approvals, &session.approvals.list)
    }
}

impl std::fmt::Debug for ChatsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatsScreen")
            .field("project", &self.project)
            .field("search", &self.search)
            .finish_non_exhaustive()
    }
}

impl ChatsScreen {
    /// Makes the list, which draws again whenever the session changes.
    #[must_use]
    pub fn new(window: &mut Window, cx: &mut Context<'_, Self>) -> Self {
        let (search, typed) = Search::new("Search chats", search_of, window, cx);
        let mut session = ChatsSession::default();
        session.refresh(Session::get(cx));
        Self {
            project: None,
            search,
            pull: Pull::default(),
            menu: false,
            session,
            _subscriptions: [
                cx.observe_global::<Session>(|this, cx| {
                    if this.session.refresh(Session::get(cx)) {
                        cx.notify();
                    }
                }),
                typed,
            ],
        }
    }

    /// Makes the button at the top left open the app's menu, when `menu`, or go back.
    pub fn set_menu(&mut self, menu: bool, cx: &mut Context<'_, Self>) {
        if self.menu != menu {
            self.menu = menu;
            cx.notify();
        }
    }

    /// Shows project `project`'s chats, or with `None` the chats in no project, with the search
    /// cleared.
    pub fn show(
        &mut self,
        project: Option<String>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.project = project;
        self.search.shut(window, cx);
        // The chats at the list's top are the likeliest to open, so their messages come ahead.
        let session = Session::get(cx);
        let projects: HashSet<&str> = session
            .projects
            .list
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        let ahead: Vec<String> = session
            .chats
            .list
            .iter()
            .filter(|c| {
                c.archived_at.is_none()
                    && c.run_of.is_none()
                    && belongs_to_project(
                        c.project_id.as_deref(),
                        self.project.as_deref(),
                        &projects,
                    )
            })
            .take(PREFETCH)
            .map(|c| c.id.clone())
            .collect();
        for id in ahead {
            Session::prefetch(id, cx);
        }
        cx.notify();
    }
}

impl EventEmitter<ChatsEvent> for ChatsScreen {}

impl Focusable for ChatsScreen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

pub(crate) fn approval_counts(approvals: &[PendingApproval]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for approval in approvals {
        *counts.entry(approval.chat_id.clone()).or_insert(0) += 1;
    }
    counts
}

pub(crate) fn approval_badge(count: usize, t: &Theme) -> gpui::Div {
    h_flex()
        .flex_none()
        .h(px(20.))
        .px_1p5()
        .gap_1()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(t.warning_soft)
        .text_color(t.warning)
        .text_size(px(fs_xs()))
        .font_weight(FontWeight::SEMIBOLD)
        .font_features(tabular_figures())
        .child(icon(IconName::Bell, 11.))
        .child(count.to_string())
}

fn preview(chat: &Chat, pending_approvals: usize, t: &Theme) -> AnyElement {
    if pending_approvals > 0 {
        let label = if pending_approvals == 1 {
            "Needs approval".to_string()
        } else {
            format!("{pending_approvals} approvals waiting")
        };
        return h_flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(t.warning)
                    .child(label),
            )
            .child(approval_badge(pending_approvals, t))
            .into_any_element();
    }
    match chat.status {
        ChatStatus::Running => "Working…".into_any_element(),
        ChatStatus::Error => div()
            .text_color(t.danger)
            .child("Failed")
            .into_any_element(),
        ChatStatus::Idle => agent_name(&chat.agent).into_any_element(),
    }
}

/// The search in `screen`.
fn search_of(screen: &mut ChatsScreen) -> &mut Search {
    &mut screen.search
}

impl Render for ChatsScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let gap = pull_gap(&mut self.pull, &t, window);
        let session = Session::get(cx);
        let project = self.project.as_deref();
        let projects: HashSet<&str> = session
            .projects
            .list
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        let title = project
            .and_then(|id| session.projects.find(id))
            .map_or_else(|| "Other chats".to_string(), |p| p.name.clone());
        let now = now_ms();
        let query = self.search.query(cx).trim().to_lowercase();
        let mut chats = session
            .chats
            .list
            .iter()
            .filter(|c| {
                c.archived_at.is_none()
                    && c.run_of.is_none()
                    && belongs_to_project(c.project_id.as_deref(), project, &projects)
            })
            .filter(|c| title_matches(&c.title, &query))
            .collect::<Vec<_>>();
        // Pinned chats come first, each part in the Patchwork's order.
        chats.sort_by_key(|c| !c.pinned);
        let pending = approval_counts(&session.approvals.list);
        let held = overlay::held(cx);
        let mut rows = Vec::with_capacity(chats.len());
        for chat in &chats {
            let id = chat.id.clone();
            let waiting = pending.get(&id).copied().unwrap_or(0);
            let lit = held
                .as_ref()
                .is_some_and(|held| held.as_ref() == chat_key(&id));
            let item = ListItem::new(SharedString::from(format!("chats.chat:{id}")))
                .px_4()
                .py_2p5()
                .when(lit, |item| item.bg(patchwork_mobile_shared::lit(&t)))
                .child(chat_row(chat, waiting, now, &t))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatsEvent::Open(id.clone()))));
            // A long press opens the chat's menu beside the row, which stays lit meanwhile.
            rows.push(div().relative().child(item).child(on_hold(hold(chat))));
        }
        let empty = rows.is_empty().then(|| {
            empty_state(
                if query.is_empty() {
                    "No chats here yet. Tap + to start one."
                } else {
                    "No chats match"
                },
                &t,
            )
        });
        let back =
            lead_button("chats.back", self.menu, &t, cx).on_click(cx.listener(|this, _, _, cx| {
                cx.emit(if this.menu {
                    ChatsEvent::Menu
                } else {
                    ChatsEvent::Back
                });
            }));
        let search = self.search.pill("chats.search", window, &t, cx);
        let find = search_button("chats.find", self.search.is_open(), &t, cx).on_click(
            cx.listener(|this, _, window, cx| {
                this.search.toggle(window, cx);
                cx.notify();
            }),
        );
        let new = round_button("chats.new", IconName::Plus, "New chat", &t, cx)
            .on_click(cx.listener(|this, _, _, cx| cx.emit(ChatsEvent::New(this.project.clone()))));
        v_flex()
            .size_full()
            // The pull opens above the title, so the whole page slides down with the finger.
            .child(gap)
            .child(list_head(back, Some(search), vec![find, new], title, &t))
            .child(
                div()
                    .id("chats")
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
                            .id("chats.rows")
                            .flex_1()
                            .min_h_0()
                            .track_scroll(self.pull.scroll())
                            .overflow_y_scroll()
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_h_full()
                                    .children(empty)
                                    .children(rows),
                            ),
                    )
                    .vertical_scrollbar(self.pull.scroll()),
            )
    }
}

/// What a long press on chat `chat`'s row does: open its menu beside the row.
pub(crate) fn hold(chat: &Chat) -> Hold {
    let chat = chat.clone();
    Rc::new(move |at, window, cx| actions::chat_menu(&chat, at, window, cx))
}

pub(crate) fn chat_row(chat: &Chat, pending_approvals: usize, now: u64, t: &Theme) -> gpui::Div {
    let live = chat.status == ChatStatus::Running;
    let time = if live {
        "Now".to_string()
    } else {
        short_ms(chat.updated_at, now)
    };
    let glyph = if chat.pinned {
        IconName::PushPin
    } else if chat.archived_at.is_some() {
        IconName::Archive
    } else {
        IconName::ChatCircle
    };
    list_row(
        mark(glyph, MARK, t),
        title_of(chat),
        time,
        preview(chat, pending_approvals, t),
        live && pending_approvals == 0,
        t,
    )
}

#[cfg(test)]
mod tests {
    use patchwork_client::PendingApproval;

    use super::{ChatsSession, approval_counts};

    #[test]
    fn normalized_chat_search_matches_existing_behavior() {
        for title in ["Patchwork", "ÉCLAIR", "İstanbul", ""] {
            for query in ["", "  ", "patch", "ÉC", "i", "absent"] {
                assert_eq!(
                    super::title_matches(title, &query.trim().to_lowercase()),
                    patchwork_mobile_shared::matches(title, query),
                );
            }
        }
    }

    #[test]
    fn project_filter_keeps_unknown_projects_in_other_chats() {
        let projects = std::collections::HashSet::from(["known"]);
        assert!(super::belongs_to_project(
            Some("known"),
            Some("known"),
            &projects
        ));
        assert!(!super::belongs_to_project(Some("known"), None, &projects));
        assert!(super::belongs_to_project(Some("missing"), None, &projects));
        assert!(super::belongs_to_project(None, None, &projects));
        assert!(!super::belongs_to_project(
            Some("missing"),
            Some("missing"),
            &projects
        ));
    }

    #[gpui::test]
    fn chat_list_notifies_only_for_relevant_session_changes(cx: &mut gpui::TestAppContext) {
        use gpui::{
            AppContext as _, BorrowAppContext as _, Bounds, Point, WindowBounds, WindowOptions, px,
            size,
        };
        use patchwork_client::Session;
        use patchwork_design_theme::Theme;
        use std::{cell::Cell, rc::Rc};

        let (window, chats) = cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
            Session::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(320.), px(700.)),
                })),
                ..WindowOptions::default()
            };
            gpui::open_window(options, cx, |window, cx| {
                cx.new(|cx| super::ChatsScreen::new(window, cx))
            })
            .expect("a test window")
        });
        cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
            .expect("the window is open");
        let notifications = Rc::new(Cell::new(0));
        let subscription = cx.update(|cx| {
            let notifications = Rc::clone(&notifications);
            cx.observe(&chats, move |_, _| {
                notifications.set(notifications.get() + 1);
            })
        });
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| session.messages.keep("chat", Vec::new()));
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 0);
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| {
                session.approvals.list.push(PendingApproval {
                    chat_id: "chat".into(),
                    message_id: "message".into(),
                    id: "approval".into(),
                    title: "Approval".into(),
                    detail: String::new(),
                });
            });
        });
        cx.run_until_parked();
        assert_eq!(notifications.get(), 1);
        drop(subscription);
    }

    #[test]
    fn chat_list_session_ignores_message_only_updates() {
        use patchwork_protocol::messages::{Message, MessageStatus, Role};

        let mut session = patchwork_client::Session::default();
        let mut snapshot = ChatsSession::default();
        session.messages.upsert(Message {
            id: "message".into(),
            chat_id: "chat".into(),
            role: Role::User,
            parts: Vec::new(),
            status: MessageStatus::Complete,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
            background: Vec::new(),
        });
        assert!(!snapshot.refresh(&session));
        session.approvals.list.push(PendingApproval {
            chat_id: "chat".into(),
            message_id: "message".into(),
            id: "approval".into(),
            title: "Approval".into(),
            detail: String::new(),
        });
        assert!(snapshot.refresh(&session));
        assert!(!snapshot.refresh(&session));
    }

    #[test]
    fn approval_counts_groups_pending_approvals_by_chat() {
        let approval = |id: &str, chat_id: &str| PendingApproval {
            chat_id: chat_id.into(),
            message_id: "m1".into(),
            id: id.into(),
            title: "Run tool".into(),
            detail: String::new(),
        };
        let counts = approval_counts(&[
            approval("a1", "c1"),
            approval("a2", "c2"),
            approval("a3", "c1"),
        ]);
        assert_eq!(counts.get("c1"), Some(&2));
        assert_eq!(counts.get("c2"), Some(&1));
        assert_eq!(counts.get("c3"), None);
    }
}
