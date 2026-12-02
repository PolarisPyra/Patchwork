//! The chats put away in the archive, newest archived first.
//!
//! A tap opens one to read, and a long press opens its menu, which brings it back or deletes it.

// Rust guideline compliant 2026-10-09

use gpui::component::list::ListItem;
use gpui::prelude::FluentBuilder as _;
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::v_flex;
use gpui::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Subscription, Styled as _, Window, div,
};
use patchwork_client::Session;
use patchwork_design_theme::theme;
use patchwork_protocol::chats::Chat;

use crate::actions::chat_key;
use crate::chats::{chat_row, hold};
use crate::hold::on_hold;
use crate::pull::{Pull, on_pull, pull_gap};
use crate::overlay;
use crate::time::now_ms;
use crate::{empty_state, lead_button, list_head};

/// What the archive asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchivedEvent {
    /// Open this chat to read.
    Open(String),
    /// Go back.
    Back,
    /// Open the app's menu, when the archive is the first screen.
    Menu,
}

/// The archived chats, drawn from [`Session`].
pub struct ArchivedScreen {
    /// The list's scroll position and pull to refresh.
    pull: Pull,
    /// Whether the archive is the first screen, so its top left opens the menu.
    menu: bool,
    /// Redraws the screen whenever the session changes.
    _session: Subscription,
}

impl std::fmt::Debug for ArchivedScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchivedScreen")
            .field("menu", &self.menu)
            .finish_non_exhaustive()
    }
}

impl ArchivedScreen {
    /// Makes the archive, which draws again whenever the session changes.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            pull: Pull::default(),
            menu: false,
            _session: cx.observe_global::<Session>(|_, cx| cx.notify()),
        }
    }

    /// Makes the button at the top left open the app's menu, when `menu`, or go back.
    pub fn set_menu(&mut self, menu: bool, cx: &mut Context<'_, Self>) {
        if self.menu != menu {
            self.menu = menu;
            cx.notify();
        }
    }
}

impl EventEmitter<ArchivedEvent> for ArchivedScreen {}

/// The archived chats in `chats`, newest archived first.
#[must_use]
pub fn archived(chats: &[Chat]) -> Vec<&Chat> {
    let mut list: Vec<_> = chats.iter().filter(|c| c.archived_at.is_some()).collect();
    list.sort_by_key(|c| std::cmp::Reverse(c.archived_at));
    list
}

impl Render for ArchivedScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let gap = pull_gap(&mut self.pull, &t, window);
        let now = now_ms();
        let chats: Vec<Chat> = archived(&Session::get(cx).chats.list)
            .into_iter()
            .cloned()
            .collect();
        let held = overlay::held(cx);
        let mut rows = Vec::with_capacity(chats.len());
        for chat in &chats {
            let id = chat.id.clone();
            let lit = held.as_deref() == Some(chat_key(&id).as_str());
            let item = ListItem::new(SharedString::from(format!("archived.chat:{id}")))
                .px_4()
                .py_2p5()
                .when(lit, |item| item.bg(crate::lit(&t)))
                .child(chat_row(chat, 0, now, &t))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ArchivedEvent::Open(id.clone()))));
            rows.push(div().relative().child(item).child(on_hold(hold(chat))));
        }
        let loaded = Session::get(cx).projects.loaded;
        let empty = (rows.is_empty() && loaded).then(|| {
            empty_state(
                "No archived chats. Hold a chat and tap Archive to put it here.",
                &t,
            )
        });
        let back = lead_button("archived.back", self.menu, &t, cx).on_click(cx.listener(
            |this, _, _, cx| {
                cx.emit(if this.menu {
                    ArchivedEvent::Menu
                } else {
                    ArchivedEvent::Back
                });
            },
        ));
        v_flex()
            .size_full()
            .child(gap)
            .child(list_head(back, None, Vec::new(), "Archived", &t))
            .child(
                div()
                    .id("archived")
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
                            .id("archived.rows")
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
