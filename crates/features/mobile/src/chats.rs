//! The list of a Patchwork's chats. A tap opens one.

// Rust guideline compliant 2026-11-28

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::h_flex;
use gpui::component::list::ListItem;
use gpui::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Subscription, Styled as _, Window, div, px,
};
use patchwork_client::Session;
use patchwork_protocol::chats::ChatStatus;

use patchwork_design_theme::{fs_sm, theme};

use crate::{empty_state, top_bar};

/// What the list asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatsEvent {
    /// Open this chat.
    Open(String),
    /// Show the approvals waiting.
    ShowApprovals,
}

/// The chat list, drawn from [`Session`].
pub struct ChatsScreen {
    /// Redraws the screen whenever the session changes.
    _session: Subscription,
}

impl std::fmt::Debug for ChatsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatsScreen").finish_non_exhaustive()
    }
}

impl ChatsScreen {
    /// Makes the list, which draws again whenever the session changes.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            _session: cx.observe_global::<Session>(|_, cx| cx.notify()),
        }
    }
}

impl EventEmitter<ChatsEvent> for ChatsScreen {}

impl Render for ChatsScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let waiting = Session::get(cx).approvals.list.len();
        let approvals = (waiting > 0).then(|| {
            Button::new("chats.approvals")
                .primary()
                .small()
                .label(format!("{waiting} waiting"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatsEvent::ShowApprovals)))
        });
        let session = Session::get(cx);
        let border = t.border;
        let rows = session
            .chats
            .list
            .iter()
            .filter(|c| c.archived_at.is_none())
            .map(|chat| {
                let id = chat.id.clone();
                let (status, color) = match chat.status {
                    ChatStatus::Running => ("Running", t.accent_text),
                    ChatStatus::Error => ("Failed", t.danger),
                    ChatStatus::Idle => ("", t.text_muted),
                };
                ListItem::new(SharedString::from(format!("chats.chat:{}", chat.id)))
                    .px_4()
                    .py_3p5()
                    .border_b_1()
                    .border_color(border)
                    .text_color(t.text)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .justify_between()
                            .gap_3()
                            .child(div().min_w_0().truncate().child(chat.title.clone()))
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(fs_sm()))
                                    .text_color(color)
                                    .child(status),
                            ),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatsEvent::Open(id.clone()))))
            })
            .collect::<Vec<_>>();
        let empty = rows.is_empty().then(|| empty_state("No chats yet", &t));
        let head = top_bar(None, "Chats", &t)
            .justify_between()
            .children(approvals);
        div()
            .id("chats")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scrollbar()
            .child(head)
            .children(empty)
            .children(rows)
    }
}
