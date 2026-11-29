//! The approvals agents wait on, in every chat, each with Allow and Deny.

// Rust guideline compliant 2026-11-27

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::Button;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::{
    App, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Subscription, Styled as _, Window, div, px,
};
use patchwork_client::{PendingApproval, Session};

use patchwork_design_theme::{Theme, fs_sm, theme};

use crate::{back_button, empty_state, top_bar};

/// What the approvals screen asks the app for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalsEvent {
    /// Go back to the chat list.
    Back,
}

/// The approvals waiting, drawn from [`Session`].
pub struct ApprovalsScreen {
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
        Self {
            _session: cx.observe_global::<Session>(|_, cx| cx.notify()),
        }
    }
}

impl EventEmitter<ApprovalsEvent> for ApprovalsScreen {}

impl Render for ApprovalsScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let t = *theme(cx);
        let approvals = Session::get(cx).approvals.list.clone();
        let rows: Vec<_> = approvals.iter().map(|a| row(a, &t, cx)).collect();
        let empty = rows.is_empty().then(|| empty_state("Nothing waiting", &t));
        let back = back_button("approvals.back")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ApprovalsEvent::Back)));
        div()
            .id("approvals")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scrollbar()
            .child(top_bar(Some(back), "Approvals", &t))
            .children(empty)
            .children(rows)
    }
}

/// One approval: what the agent asks, and the buttons that answer it.
fn row(approval: &PendingApproval, t: &Theme, cx: &App) -> impl IntoElement + use<> {
    let chat = Session::get(cx)
        .chats
        .list
        .iter()
        .find(|c| c.id == approval.chat_id)
        .map_or_else(String::new, |c| c.title.clone());
    let allowed = approval.clone();
    let denied = approval.clone();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_4()
        .py_3p5()
        .border_b_1()
        .border_color(t.border)
        .child(
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(chat),
        )
        .child(div().text_color(t.text).child(approval.title.clone()))
        .child(
            div()
                .text_size(px(fs_sm()))
                .text_color(t.text_subtle)
                .child(approval.detail.clone()),
        )
        .child(
            div()
                .flex()
                .gap_3()
                .child(
                    Button::new(SharedString::from(format!(
                        "approvals.allow:{}",
                        approval.id
                    )))
                    .success()
                    .small()
                    .label("Allow")
                    .on_click(move |_, _, cx| Session::answer(&allowed, true, cx)),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "approvals.deny:{}",
                        approval.id
                    )))
                    .small()
                    .label("Deny")
                    .on_click(move |_, _, cx| Session::answer(&denied, false, cx)),
                ),
        )
}
