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

/// A queued message being edited in the composer, and the draft the edit set aside.
pub struct QueuedEdit {
    chat: String,
    id: String,
    saved: Draft,
}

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

    fn editing_queued(&self) -> bool {
        self.queued_edit.is_some()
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
                let left = match this.queued_edit.take() {
                    Some(edit) => edit.saved,
                    None => this.composer_draft(cx),
                };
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

    /// Editing puts a queued message's text and attachments in the composer, setting the draft
    /// aside.
    fn edit_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = &self.chat else {
            return;
        };
        let Some(message) = chat.messages.iter().find(|m| m.queued && m.id == id) else {
            return;
        };
        let draft = (message.text.clone(), message.attachments.clone());
        self.queued_edit = Some(QueuedEdit {
            chat: chat.id.clone(),
            id: id.to_string(),
            saved: self.composer_draft(cx),
        });
        self.set_composer_draft(draft, cx);
        cx.notify();
    }

    /// Alt+Up in an empty composer edits the latest queued message.
    fn edit_latest_queued(&mut self, cx: &mut Context<Self>) {
        let (text, attachments) = self.composer_draft(cx);
        if self.queued_edit.is_some() || !text.trim().is_empty() || !attachments.is_empty() {
            return;
        }
        if let Some(id) = self.queued().last().map(|m| m.id.clone()) {
            self.edit_queued(&id, cx);
        }
    }

    /// Puts back the draft the edit set aside.
    fn cancel_queued_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.queued_edit.take() {
            self.set_composer_draft(edit.saved, cx);
            cx.notify();
        }
    }

    /// Saves what the composer holds as the edited queued message: its text, and its attachments
    /// as they now are. The draft the edit set aside comes back.
    fn update_queued(&mut self, cx: &mut Context<Self>) {
        let (text, attachments) = self.composer_draft(cx);
        let text = text.trim().to_string();
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        let Some(edit) = self.queued_edit.take() else {
            return;
        };
        match self
            .core
            .edit_queued(&edit.chat, &edit.id, text, attachments)
        {
            Ok(()) => self.set_composer_draft(edit.saved, cx),
            Err(e) => {
                AppState::set_error(cx, Some(e.to_string()));
                self.queued_edit = Some(edit);
            }
        }
        self.reload(cx);
    }

    /// Takes a queued message back from the agent's queue.
    fn remove_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        let id = id.to_string();
        self.change(
            "take the queued message back",
            move |core| core.remove_queued(&chat, &id),
            cx,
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

    /// A queued message can be sent while it is being edited: the agent took it, or it was
    /// steered. What was typed and attached stays in the composer as an ordinary draft, after the
    /// draft the edit had set aside. Leaving the chat drops the edit, as `sync_chat_draft` does.
    fn settle_queued_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &self.queued_edit else {
            return;
        };
        let open = self.chat.as_ref().map(|t| t.id.as_str());
        if open != Some(edit.chat.as_str()) || self.queued().iter().any(|m| m.id == edit.id) {
            return;
        }
        // Deferred: the composer is not changed while the chat is drawn.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                let ui: &mut crate::ChatUi = this;
                let open = ui.chat.as_ref().map(|t| t.id.as_str());
                let Some(edit) = ui
                    .queued_edit
                    .take_if(|edit| open == Some(edit.chat.as_str()))
                else {
                    return;
                };
                let (typed, attached) = this.composer_draft(cx);
                let (mut text, mut attachments) = edit.saved;
                if text.trim().is_empty() {
                    text = typed;
                } else {
                    text = format!("{text}\n\n{typed}");
                }
                for attachment in attached {
                    if !attachments.iter().any(|a| a.path == attachment.path) {
                        attachments.push(attachment);
                    }
                }
                this.set_composer_draft((text, attachments), cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl<W: ChatWindow> QueuedMessagesExt for W {}
