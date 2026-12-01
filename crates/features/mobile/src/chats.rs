//! The chats in one project, pinned ones first, then newest first as the Patchwork orders them.
//!
//! A tap opens one and a long press opens its menu beside it; the search button at the top opens a field
//! that filters them, and the plus starts another in the project.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::component::list::ListItem;
use gpui::prelude::FluentBuilder as _;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::v_flex;
use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Subscription, Styled as _, Window, div,
};
use patchwork_client::Session;
use patchwork_design_icons::IconName;
use patchwork_design_theme::theme;
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::actions::{self, chat_key, title_of};
use crate::overlay;
use crate::hold::{Hold, on_hold};
use crate::projects::project_of;
use crate::pull::{Pull, on_pull, pull_gap};
use crate::search::Search;
use crate::time::{now_ms, short_ms};
use crate::{
    MARK, empty_state, lead_button, list_head, list_row, mark, matches, round_button, search_button,
};

/// How many chats at the top of a project's list fetch their messages when the list opens.
const PREFETCH: usize = 6;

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
    /// Redraws the screen whenever the session changes, and as the search is typed in.
    _subscriptions: [Subscription; 2],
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
        Self {
            project: None,
            search,
            pull: Pull::default(),
            menu: false,
            _subscriptions: [cx.observe_global::<Session>(|_, cx| cx.notify()), typed],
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
        let ahead: Vec<String> = session
            .chats
            .list
            .iter()
            .filter(|c| {
                c.archived_at.is_none()
                    && project_of(c, &session.projects) == self.project.as_deref()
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

/// The quiet line under a chat's title: what it is doing, or which agent it runs.
fn preview(chat: &Chat, t: &patchwork_design_theme::Theme) -> AnyElement {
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
        let title = project
            .and_then(|id| session.projects.find(id))
            .map_or_else(|| "Other chats".to_string(), |p| p.name.clone());
        let now = now_ms();
        let query = self.search.query(cx);
        let mut chats = session
            .chats
            .list
            .iter()
            .filter(|c| c.archived_at.is_none() && project_of(c, &session.projects) == project)
            .filter(|c| matches(&c.title, &query))
            .cloned()
            .collect::<Vec<_>>();
        // Pinned chats come first, each part in the Patchwork's order.
        chats.sort_by_key(|c| !c.pinned);
        let held = overlay::held(cx);
        let mut rows = Vec::with_capacity(chats.len());
        for chat in &chats {
            let id = chat.id.clone();
            let lit = held.as_deref() == Some(chat_key(&id).as_str());
            let item = ListItem::new(SharedString::from(format!("chats.chat:{id}")))
                .px_4()
                .py_2p5()
                .when(lit, |item| item.bg(crate::lit(&t)))
                .child(chat_row(chat, now, &t))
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

/// The inside of chat `chat`'s row in a list, at `now`: its mark, a pin when pinned, its title
/// and when it last changed, and what it is doing.
pub(crate) fn chat_row(chat: &Chat, now: u64, t: &patchwork_design_theme::Theme) -> gpui::Div {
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
        preview(chat, t),
        live,
        t,
    )
}

/// An agent's id as a name, such as `claude` as "Claude".
pub(crate) fn agent_name(agent: &str) -> String {
    let mut chars = agent.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::agent_name;

    #[test]
    fn an_agents_id_reads_as_its_name() {
        assert_eq!(agent_name("claude"), "Claude");
        assert_eq!(agent_name(""), "");
    }
}
