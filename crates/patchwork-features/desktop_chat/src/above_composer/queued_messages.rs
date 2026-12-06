//! Messages sent while the agent was busy, waiting for its turn to end.
//!
//! The agent has not seen them
//! yet, so each can be taken back to edit or dropped, steer the running turn, or be sent on.
//! Also what is written and attached in the composer, kept apart for each chat.

// Rust guideline compliant 2026-11-29

use crate::prelude::*;
use patchwork_client::AppState;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{App, prelude::*};
use patchwork_client::local::core::chats::{Attachment, Message};

use crate::window::{is_working};

/// What is written and attached in the composer, unsent.
type Draft = (String, Vec<Attachment>);

/// Each chat's draft while another chat is open, so the composer shows only the open chat's.
#[derive(Default)]
pub struct ChatDrafts {
    /// The chat the composer's draft belongs to: `None` is a chat not started yet.
    shown: Option<String>,
    kept: HashMap<Option<String>, Draft>,
}

/// The window's queued messages methods, for any [`ChatWindow`].
pub trait QueuedMessagesExt: ChatWindow {
    /// The open chat's queued messages, oldest first.
    fn queued(&self) -> Vec<&Message> {
        self.chat
            .as_ref()
            .map(|t| {
                t.messages
                    .iter()
                    .filter(|m| m.queued)
                    .map(Arc::as_ref)
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The composer's draft. The composer's own handlers defer what leads here: it cannot be
    /// read or changed from inside one of them.
    fn composer_draft(&self, cx: &App) -> Draft {
        self.composer.read(cx).draft(cx)
    }

    fn set_composer_draft(&self, draft: Draft, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |c, cx| c.set_draft(&draft.0, draft.1, cx));
    }

    /// The composer shows the open chat's draft: opening another chat, or starting one, keeps
    /// what was written and attached for the chat left and brings back the other's. An edit of a
    /// queued message is dropped on the way, and the draft it set aside is the one kept.
    fn sync_chat_draft(&mut self, cx: &mut Context<Self>) {
        let open = |w: &Self| w.chat.as_ref().map(|t| t.id.clone());
        if self.chat_drafts.shown == open(self) {
            return;
        }
        // Deferred: the composer is not changed while the chat is drawn.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                let now = open(this);
                if this.chat_drafts.shown == now {
                    return;
                }
                let left = this.composer_draft(cx);
                let was = std::mem::replace(&mut this.chat_drafts.shown, now.clone());
                if !left.0.trim().is_empty() || !left.1.is_empty() {
                    this.chat_drafts.kept.insert(was, left);
                }
                let draft = this.chat_drafts.kept.remove(&now).unwrap_or_default();
                this.set_composer_draft(draft, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn save_queued(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        let Some(chat) = &self.chat else {
            return;
        };
        let Some(message) = chat.messages.iter().find(|m| m.queued && m.id == id) else {
            return;
        };
        if text.is_empty() && message.attachments.is_empty() {
            return;
        }
        if let Err(e) =
            self.core
                .edit_queued(&chat.id, id, text.to_string(), message.attachments.clone())
        {
            AppState::set_error(cx, Some(e.to_string()));
        }
        self.reload(cx);
    }

    /// Takes a queued message back from the agent's queue.
    fn remove_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref() else {
            return;
        };
        let chat_id = chat.id.clone();
        let pulled = chat
            .messages
            .iter()
            .find(|m| m.queued && m.id == id)
            .map(|m| (m.text.clone(), m.attachments.clone()));
        let id = id.to_string();
        let core = Arc::clone(&self.core);
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.remove_queued(&chat_id, &id),
            move |this, result, cx| match result {
                Ok(()) => {
                    if let Some((text, mut attachments)) = pulled {
                        let (mut existing, existing_att) = this.composer_draft(cx);
                        let merged = if existing.trim().is_empty() {
                            text
                        } else if text.trim().is_empty() {
                            existing
                        } else {
                            existing.push('\n');
                            existing.push_str(&text);
                            existing
                        };
                        let mut all_att = existing_att;
                        all_att.append(&mut attachments);
                        this.set_composer_draft((merged, all_att), cx);
                    }
                    this.reload(cx);
                }
                Err(e) => {
                    AppState::set_error(cx, Some(e.to_string()));
                    this.reload(cx);
                }
            },
        );
    }

    fn steer_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| is_working(t)) else {
            return;
        };
        let (core, chat, id) = (Arc::clone(&self.core), chat.id.clone(), id.to_string());
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.chats().steer(&chat, &id),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }

    /// Ctrl+Enter in the composer steers with the first queued message.
    fn steer_first_queued(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.queued().first().map(|m| m.id.clone()) else {
            return;
        };
        self.steer_queued(&id, cx);
    }

    /// Sends the queue on once no turn runs.
    fn resume_queued(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| !is_working(t)) else {
            return;
        };
        let (core, chat) = (Arc::clone(&self.core), chat.id.clone());
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.resume_queued(&chat),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }
}

impl<W: ChatWindow> QueuedMessagesExt for W {}
