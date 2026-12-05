//! A reply the app's closing cut off, or an error ended: the button that resumes its turn in the
//! agent's session.
//!
//! Patchwork resumes a cut-off turn itself at the next launch, once; the button
//! is for the turns it left alone.

// Rust guideline compliant 2026-11-29

use gpui::component::button::ButtonVariants as _;
use gpui::component::menu::DropdownMenu as _;
use gpui::Anchor;
use patchwork_client::local::core::provider::AgentKind;
use patchwork_design_theme::Choice;
use patchwork_design_theme::fill_menu;
use patchwork_design_theme::logos::agent_label;
use crate::composer::Composer;
use patchwork_design_theme::icons::IconName;
use gpui::Entity;
use crate::prelude::*;
use patchwork_client::AppState;
use std::sync::Arc;

use gpui::{Div, div, prelude::*, px};
use patchwork_client::local::core::Core;
use patchwork_client::local::core::chats::{Message, Chat};

use patchwork_design_theme::Theme;

use crate::window::{is_working};

/// The window's interrupted reply methods, for any [`ChatWindow`].
pub trait InterruptedReplyExt: ChatWindow {
    /// Resumes the turn of the open chat's cut-off reply.
    fn resume_turn(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| !is_working(t)) else {
            return;
        };
        let (core, chat) = (Arc::clone(&self.core), chat.id.clone());
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.resume_turn(&chat),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }

    fn hand_off(&mut self, agent: AgentKind, model: Option<String>, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| !is_working(t)) else {
            return;
        };
        let model = model.or_else(|| {
            AppState::get(cx)
                .settings
                .tokens
                .default_models
                .get(&agent)
                .cloned()
        });
        let (core, id) = (Arc::clone(&self.core), chat.id.clone());
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.chats().set_model(&id, agent, model),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }
}

impl<W: ChatWindow> InterruptedReplyExt for W {}

/// What resumes the turn of `m`, while it is the reply the chat can resume and no turn runs.
pub fn resume_row<W: ChatWindow>(
    core: &Core,
    composer: &Entity<Composer>,
    chat: &Chat,
    m: &Message,
    _t: &Theme,
    cx: &mut Context<W>,
) -> Option<Div> {
    chat.resumable_reply()
        .filter(|last| last.id == m.id && !is_working(chat))?;
    let limited = core.limit_reset(chat).is_some();
    let others: Vec<AgentKind> = AppState::get(cx)
        .settings
        .agents
        .iter()
        .copied()
        .filter(|kind| limited && *kind != chat.agent)
        .collect();
    let hand_off = (!others.is_empty()).then(|| {
        let this = cx.entity().downgrade();
        let items: Vec<Choice> = others
            .into_iter()
            .map(|kind| {
                let models: Vec<(String, Option<String>, bool)> = composer
                    .read(cx)
                    .models_of(kind)
                    .unwrap_or_default()
                    .iter()
                    .map(|model| (model.label.clone(), model.id.clone(), model.is_legacy))
                    .collect();
                if models.len() <= 1 {
                    let this = this.clone();
                    return Choice::new(agent_label(kind), move |_, cx| {
                        let _ = this.update(cx, |w, cx| w.hand_off(kind, None, cx));
                    });
                }
                let pick = |(label, id, _): (String, Option<String>, bool)| {
                    let this = this.clone();
                    Choice::new(label, move |_, cx| {
                        let _ = this.update(cx, |w, cx| w.hand_off(kind, id.clone(), cx));
                    })
                };
                let (current, older): (Vec<_>, Vec<_>) =
                    models.into_iter().partition(|(_, _, legacy)| !legacy);
                let mut rows: Vec<Choice> = current.into_iter().map(pick).collect();
                if !older.is_empty() {
                    let older =
                        Choice::submenu("Older models", older.into_iter().map(pick).collect())
                            .icon(IconName::Clock);
                    rows.push(if rows.is_empty() {
                        older
                    } else {
                        older.separated()
                    });
                }
                Choice::submenu(agent_label(kind), rows)
            })
            .collect();
        patchwork_design_theme::action_button("hand-off")
            .accessibility_label("Continue this reply with another agent")
            .child("Continue with")
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |m, window, cx| {
                fill_menu(m.min_w(px(160.)), &items, window, cx)
            })
    });
    Some(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                patchwork_design_theme::action_button("resume-turn")
                    .primary()
                    .accessibility_label("Resume this reply where it stopped")
                    .child("Resume")
                    .on_click(cx.listener(|w, _, _, cx| w.resume_turn(cx))),
            )
            .children(hand_off),
    )
}
