//! The approvals agents wait on, in every chat, each a card with Allow and Deny.

// Rust guideline compliant 2026-10-09

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::scroll::ScrollableElement as _;
use gpui::component::{h_flex, v_flex};
use gpui::{
    App, Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Subscription, Styled as _, Window, div, px,
};
use patchwork_client::{PendingApproval, Session};
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};

use crate::{TOUCH, back_button, empty_state, list_head};

/// What the approvals screen asks the app for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalsEvent {
    /// Go back to the project list.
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
        let cards: Vec<_> = approvals.iter().map(|a| card(a, &t, cx)).collect();
        let empty = cards.is_empty().then(|| empty_state("Nothing waiting", &t));
        let back = back_button("approvals.back", &t, cx)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ApprovalsEvent::Back)));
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

/// One approval: the chat that asks, what it asks, and the buttons that answer it.
fn card(approval: &PendingApproval, t: &Theme, cx: &App) -> impl IntoElement + use<> {
    let chat = Session::get(cx)
        .chats
        .list
        .iter()
        .find(|c| c.id == approval.chat_id)
        .map_or_else(String::new, |c| c.title.clone());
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
                .gap_2()
                .min_w_0()
                .child(icon(IconName::ChatCircle, 16.).text_color(t.text_muted))
                .child(
                    div()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(chat),
                ),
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
                    .on_click(move |_, _, cx| Session::answer(&denied, false, cx)),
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
                    .on_click(move |_, _, cx| Session::answer(&allowed, true, cx)),
                ),
        )
}
