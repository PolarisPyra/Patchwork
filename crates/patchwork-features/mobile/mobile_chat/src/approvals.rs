//! The approvals agents wait on, in every chat, each a card with Allow and Deny.

// Rust guideline compliant 2026-10-09

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{h_flex, v_flex};
use gpui::{
    Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Subscription, Styled as _, Window, div,
    px,
};
use patchwork_client::{Features, PendingApproval, Session};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};

use patchwork_mobile_shared::compat;
use patchwork_mobile_shared::{TOUCH, empty_state, lead_button, list_head};

/// What the approvals screen asks the app for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalsEvent {
    /// Go back to the project list.
    Back,
    /// Open the app's menu, when the approvals are the first screen.
    Menu,
    /// Open the chat that asks.
    Open(String),
}

/// The approvals waiting, drawn from [`Session`].
pub struct ApprovalsScreen {
    /// Whether the approvals are the first screen, so the top left opens the menu.
    menu: bool,
    approvals: Vec<PendingApproval>,
    chat_titles: Vec<(String, String)>,
    /// Redraws the screen whenever the session changes.
    _session: Subscription,
}

impl std::fmt::Debug for ApprovalsScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApprovalsScreen").finish_non_exhaustive()
    }
}

impl ApprovalsScreen {
    /// Makes the screen, which draws again whenever the session changes.
    #[must_use]
    pub fn new(cx: &mut Context<'_, Self>) -> Self {
        let session = Session::get(cx);
        let approvals = session.approvals.list.clone();
        let chat_titles = session
            .chats
            .list
            .iter()
            .map(|chat| (chat.id.clone(), chat.title.clone()))
            .collect();
        Self {
            menu: false,
            approvals,
            chat_titles,
            _session: cx.observe_global::<Session>(|this, cx| {
                let session = Session::get(cx);
                let approvals_changed = this.approvals != session.approvals.list;
                if approvals_changed {
                    this.approvals.clone_from(&session.approvals.list);
                }
                let titles_changed = !session.approvals.list.is_empty()
                    && !this
                        .chat_titles
                        .iter()
                        .map(|(id, title)| (id, title))
                        .eq(session
                            .chats
                            .list
                            .iter()
                            .map(|chat| (&chat.id, &chat.title)));
                if titles_changed {
                    this.chat_titles = session
                        .chats
                        .list
                        .iter()
                        .map(|chat| (chat.id.clone(), chat.title.clone()))
                        .collect();
                }
                if approvals_changed || titles_changed {
                    cx.notify();
                }
            }),
        }
    }
}

impl ApprovalsScreen {
    /// Makes the button at the top left open the app's menu, when `menu`, or go back.
    pub fn set_menu(&mut self, menu: bool, cx: &mut Context<'_, Self>) {
        if self.menu != menu {
            self.menu = menu;
            cx.notify();
        }
    }
}

impl EventEmitter<ApprovalsEvent> for ApprovalsScreen {}

impl Render for ApprovalsScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let approvals = Session::get(cx).approvals.list.clone();
        let cards: Vec<_> = approvals.iter().map(|a| card(a, &t, cx)).collect();
        let empty = cards.is_empty().then(|| {
            empty_state(
                "Nothing waiting. Agents that ask before they act show here.",
                &t,
            )
        });
        let back = lead_button("approvals.back", self.menu, &t, cx).on_click(cx.listener(
            |this, _, _, cx| {
                cx.emit(if this.menu {
                    ApprovalsEvent::Menu
                } else {
                    ApprovalsEvent::Back
                });
            },
        ));
        v_flex()
            .size_full()
            .child(list_head(back, None, Vec::new(), "Approvals", &t))
            .child(
                div()
                    .id("approvals")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .px_4()
                    .pt_2()
                    .pb_4()
                    .overflow_y_scrollbar()
                    .children(empty)
                    .children(cards),
            )
    }
}

/// One approval: the chat that asks, which a tap opens, what it asks, and the buttons that
/// answer it.
fn card(
    approval: &PendingApproval,
    t: &Theme,
    cx: &mut Context<'_, ApprovalsScreen>,
) -> impl IntoElement + use<> {
    let chat = Session::get(cx)
        .chats
        .list
        .iter()
        .find(|c| c.id == approval.chat_id)
        .map_or_else(String::new, |c| c.title.clone());
    let opened = approval.chat_id.clone();
    let allowed = approval.clone();
    let denied = approval.clone();
    let detail = (!approval.detail.is_empty()).then(|| {
        div()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(approval.detail.clone())
    });
    v_flex()
        .gap_2()
        .p_4()
        .rounded(px(16.))
        .bg(t.bg_panel)
        .child(
            h_flex()
                .id(SharedString::from(format!(
                    "approvals.chat:{}",
                    approval.id
                )))
                .min_h(px(TOUCH))
                .gap_2()
                .min_w_0()
                .child(icon(IconName::ChatCircle, 16.).text_color(t.text_muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(chat),
                )
                .child(icon(IconName::CaretRight, 14.).text_color(t.text_subtle))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ApprovalsEvent::Open(opened.clone()));
                })),
        )
        .child(
            div()
                .text_size(px(fs_md()))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child(approval.title.clone()),
        )
        .children(detail)
        .child(
            h_flex()
                .pt_2()
                .gap_3()
                .child(
                    Button::new(SharedString::from(format!(
                        "approvals.deny:{}",
                        approval.id
                    )))
                    .flex_1()
                    .h(px(TOUCH))
                    .rounded_full()
                    .label("Deny")
                    .on_click(move |_, window, cx| {
                        if compat::gate("answer approvals", Features::APPROVALS, window, cx) {
                            Session::answer(&denied, false, cx);
                        }
                    }),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "approvals.allow:{}",
                        approval.id
                    )))
                    .primary()
                    .flex_1()
                    .h(px(TOUCH))
                    .rounded_full()
                    .label("Allow")
                    .on_click(move |_, window, cx| {
                        if compat::gate("answer approvals", Features::APPROVALS, window, cx) {
                            Session::answer(&allowed, true, cx);
                        }
                    }),
                ),
        )
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, BorrowAppContext as _};
    use patchwork_client::{PendingApproval, Session};
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};
    use std::{cell::Cell, rc::Rc};

    #[gpui::test]
    fn approvals_ignore_message_only_session_updates(cx: &mut gpui::TestAppContext) {
        let (screen, count, subscription) = cx.update(|cx| {
            gpui::init(cx);
            Session::init(cx);
            let screen = cx.new(super::ApprovalsScreen::new);
            let count = Rc::new(Cell::new(0));
            let observed = Rc::clone(&count);
            let subscription = cx.observe(&screen, move |_, _| {
                observed.set(observed.get() + 1);
            });
            (screen, count, subscription)
        });
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| session.messages.keep("chat", Vec::new()));
        });
        cx.run_until_parked();
        assert_eq!(count.get(), 0);
        cx.update(|cx| {
            cx.update_global::<Session, _>(|session, _| {
                session.chats.list.push(Chat {
                    id: "chat".into(),
                    project_id: None,
                    title: "New title".into(),
                    agent: "claude".into(),
                    model: None,
                    access_mode: AccessMode::default(),
                    session_id: None,
                    effort: None,
                    status: ChatStatus::Idle,
                    position: 0,
                    created_at: 0,
                    updated_at: 0,
                    archived_at: None,
                    pinned: false,
                    worktree_path: None,
                    branch: None,
                    checkpoint_ref: None,
                    run_of: None,
                });
            });
        });
        cx.run_until_parked();
        assert_eq!(count.get(), 0);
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
        assert_eq!(count.get(), 1);
        cx.update(|cx| {
            assert_eq!(screen.read(cx).chat_titles[0].1, "New title");
            cx.update_global::<Session, _>(|session, _| {
                session.chats.list[0].title = "Renamed".into();
            });
        });
        cx.run_until_parked();
        assert_eq!(count.get(), 2);
        drop((screen, subscription));
    }
}
