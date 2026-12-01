//! The chats in one project, newest first as the Patchwork orders them. A tap opens one, the
//! search button at the top opens a field that filters them, and the plus starts another in the
//! project.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;

use gpui::component::list::ListItem;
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

use crate::projects::project_of;
use crate::pull::{Pull, on_pull, pull_gap};
use crate::search::Search;
use crate::swipe::{Action, Run, Swipes};
use crate::time::{now_ms, short_ms};
use crate::{
    MARK, back_button, empty_state, mark, list_head, list_row, matches, round_button, search_button,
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
}

/// One project's chats, drawn from [`Session`].
pub struct ChatsScreen {
    /// The project shown; `None` for the chats in no project.
    project: Option<String>,
    /// The search pill, which filters the chats by title.
    search: Search,
    /// The list's scroll position and pull to refresh.
    pull: Pull,
    /// The row swiped open to show Archive and Delete.
    swipes: Swipes,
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
            swipes: Swipes::default(),
            _subscriptions: [cx.observe_global::<Session>(|_, cx| cx.notify()), typed],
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
        let chats = session
            .chats
            .list
            .iter()
            .filter(|c| c.archived_at.is_none() && project_of(c, &session.projects) == project)
            .filter(|c| matches(&c.title, &query))
            .cloned()
            .collect::<Vec<_>>();
        let mut rows = Vec::with_capacity(chats.len());
        for chat in &chats {
            rows.push({
                let id = chat.id.clone();
                let live = chat.status == ChatStatus::Running;
                let time = if live {
                    "Now".to_string()
                } else {
                    short_ms(chat.updated_at, now)
                };
                let key = SharedString::from(format!("chats.chat:{}", chat.id));
                // A tap on a row swiped open shuts it, and opens nothing.
                let open: Run = {
                    let (this, id) = (cx.entity().downgrade(), id.clone());
                    Rc::new(move |window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            if !this.swipes.shut(window) {
                                cx.emit(ChatsEvent::Open(id.clone()));
                            }
                        });
                    })
                };
                let item = ListItem::new(key.clone())
                    .px_4()
                    .py_2p5()
                    .child(list_row(
                        mark(IconName::ChatCircle, MARK, &t),
                        chat.title.clone(),
                        time,
                        preview(chat, &t),
                        live,
                        &t,
                    ))
                    .on_click({
                        let open = Rc::clone(&open);
                        move |_, window, cx| open(window, cx)
                    });
                let (archive, delete) = (id.clone(), id);
                let actions = vec![
                    Action::archive(move |_, cx| Session::archive_chat(archive.clone(), cx)),
                    Action::delete(move |_, cx| Session::delete_chat(delete.clone(), cx)),
                ];
                self.swipes.row(key, item, actions, open, &t, window, cx)
            });
        }
        let empty = rows.is_empty().then(|| {
            empty_state(
                if query.is_empty() {
                    "No chats yet"
                } else {
                    "No chats match"
                },
                &t,
            )
        });
        let back = back_button("chats.back", &t, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatsEvent::Back)));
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
