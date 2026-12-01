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
use patchwork_design_icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_md, fs_sm, theme};

use crate::compat;
use crate::{TOUCH, empty_state, lead_button, list_head};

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
            menu: false,
            _session: cx.observe_global::<Session>(|_, cx| cx.notify()),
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
