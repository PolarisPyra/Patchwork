//! The agent's request for a secret.
//!
//! While it waits, a
//! field drawn as dots takes the value, which goes straight to the core and is never shown, kept
//! in the chat, or seen by the agent; once answered, a line with its outcome.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use crate::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{
    AnyElement, Entity, FontWeight, Role, SharedString, Subscription, Window, div, prelude::*, px,
};
use patchwork_client::local::core::vault::requests::SecretStatus;
use patchwork_client::local::core::chats::{Approval, ApprovalStatus};

use gpui::component::input::{Input, InputEvent, InputState};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{font_mono, fs_sm, radius, radius_sm, Theme};

use patchwork_design_icons::icon;

/// The fields of the secrets the agent waits on, and the answers on their way, by request.
#[derive(Default)]
pub struct SecretState {
    /// Each field, with its events held for as long as the field shows.
    fields: HashMap<String, (Entity<InputState>, Subscription)>,
    busy: HashSet<String>,
    errors: HashMap<String, String>,
}

fn outcome(status: SecretStatus) -> &'static str {
    match status {
        SecretStatus::Pending => "Waiting",
        SecretStatus::Saved => "Saved",
        SecretStatus::Declined => "Declined",
        SecretStatus::Cancelled => "Cancelled",
        SecretStatus::TimedOut => "Timed out",
    }
}

fn waiting(a: &Approval) -> bool {
    a.status == ApprovalStatus::Pending
        && a.secret
            .as_ref()
            .is_some_and(|s| s.status == SecretStatus::Pending)
}

/// The window's secret request methods, for any [`ChatWindow`].
pub trait SecretRequestExt: ChatWindow {
    /// Gives each secret the open chat waits on a field, and drops the fields of the answered.
    fn sync_secret_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending: Vec<(String, Option<String>)> = self
            .chat
            .iter()
            .flat_map(|t| &t.messages)
            .flat_map(|m| &m.approvals)
            .filter(|a| waiting(a))
            .map(|a| {
                let placeholder = a.secret.as_ref().and_then(|s| s.placeholder.clone());
                (a.id.clone(), placeholder)
            })
            .collect();
        self.secrets
            .fields
            .retain(|id, _| pending.iter().any(|(p, _)| p == id));
        for (id, placeholder) in pending {
            if self.secrets.fields.contains_key(&id) {
                continue;
            }
            let field = cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .placeholder(placeholder.unwrap_or_default())
            });
            let key = id.clone();
            let events = cx.subscribe(&field, move |this, field, e: &InputEvent, cx| match e {
                InputEvent::PressEnter { .. } => {
                    let value = field.read(cx).value().to_string();
                    if !value.is_empty() {
                        this.answer_secret(key.clone(), Some(value), cx);
                    }
                }
                InputEvent::Change => cx.notify(),
                InputEvent::Focus | InputEvent::Blur => {}
            });
            self.secrets.fields.insert(id, (field, events));
        }
    }

    /// Saves the value, or declines with None.
    fn answer_secret(&mut self, id: String, value: Option<String>, cx: &mut Context<Self>) {
        let Some(chat_id) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        if !self.secrets.busy.insert(id.clone()) {
            return;
        }
        self.secrets.errors.remove(&id);
        let core = Arc::clone(&self.core);
        let request = id.clone();
        let task =
            cx.background_spawn(async move { core.answer_secret(&chat_id, &request, value) });
        cx.spawn(async move |this, cx| {
            let answered = task.await;
            let _ = this.update(cx, |this, cx| {
                match answered {
                    Ok(()) => {
                        // The field goes with what was typed in it.
                        this.secrets.fields.remove(&id);
                    }
                    Err(e) => {
                        this.secrets.busy.remove(&id);
                        this.secrets.errors.insert(id, e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl<W: ChatWindow> SecretRequestExt for W {}

pub fn secret_card<W: ChatWindow>(
    w: &W,
    a: &Approval,
    t: &Theme,
    cx: &mut Context<W>,
) -> AnyElement {
    let status = a
        .secret
        .as_ref()
        .map_or(SecretStatus::Cancelled, |s| s.status);
    let field = w
        .secrets
        .fields
        .get(&a.id)
        .map(|(field, _)| field)
        .filter(|_| waiting(a));
    let Some(field) = field else {
        let (name, color) = if status == SecretStatus::Saved {
            (IconName::CheckCircle, t.success)
        } else {
            (IconName::XCircle, t.danger)
        };
        return div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .px_1()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(icon(name, 15.).flex_none().text_color(color))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(t.text)
                    .child(a.title.clone()),
            )
            .child(div().flex_none().child(format!("· {}", outcome(status))))
            .into_any_element();
    };
    let busy = w.secrets.busy.contains(&a.id);
    let empty = field.read(cx).value().is_empty();
    let id = a.id.clone();
    let decline =
        patchwork_design_theme::button(SharedString::from(format!("secret-decline-{id}")))
            .small()
            .disabled(busy)
            .label("Decline");
    let save = patchwork_design_theme::button(SharedString::from(format!("secret-save-{id}")))
        .primary()
        .small()
        .disabled(busy || empty)
        .label("Save securely");
    div()
        .id(SharedString::from(format!("secret-{id}")))
        .role(Role::Form)
        .aria_label(a.title.clone())
        .flex()
        .flex_col()
        .gap_2()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.warning)
        .bg(t.bg_panel)
        .px_3()
        .py_2()
        .text_size(px(fs_sm()))
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_color(t.warning)
                .child(icon(IconName::Key, 15.).flex_none())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.text)
                        .child(a.title.clone()),
                ),
        )
        .when(!a.detail.is_empty(), |d| {
            d.child(div().text_color(t.text_muted).child(a.detail.clone()))
        })
        .child(
            div()
                .min_w_0()
                .h_7()
                .flex()
                .items_center()
                .px_2()
                .rounded(px(radius_sm()))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.bg_input)
                .font_family(font_mono())
                .when(busy, |d| d.opacity(0.5))
                .child(
                    Input::new(field)
                        .appearance(false)
                        .aria_label(a.title.clone()),
                ),
        )
        .children(w.secrets.errors.get(&id).map(|e| {
            div()
                .id(SharedString::from(format!("secret-error-{id}")))
                .role(Role::Alert)
                .text_color(t.danger)
                .child(e.clone())
        }))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_1p5()
                .child(if busy {
                    decline
                } else {
                    let id = id.clone();
                    decline.on_click(
                        cx.listener(move |w, _, _, cx| w.answer_secret(id.clone(), None, cx)),
                    )
                })
                .child(if busy || empty {
                    save
                } else {
                    let field = field.clone();
                    save.on_click(cx.listener(move |w, _, _, cx| {
                        let value = field.read(cx).value().to_string();
                        w.answer_secret(id.clone(), Some(value), cx);
                    }))
                }),
        )
        .into_any_element()
}
