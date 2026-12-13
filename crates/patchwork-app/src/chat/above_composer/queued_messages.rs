//! Messages sent while the agent was busy, waiting for its turn to end.
//!
//! The agent has not seen them
//! yet, so each can be taken back to edit or dropped, steer the running turn, or be sent on.
//! Also what is written and attached in the composer, kept apart for each chat.

use crate::window::Workspace;
use patchwork_client::AppState;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{App, prelude::*};
use patchwork_client::local::core::chats::{Attachment, Message};

use crate::chat::window::{is_working};

type Draft = (String, Vec<Attachment>);

const DRAFTS_KEY: &str = "chat_drafts_text";

#[derive(Default)]
pub struct ChatDrafts {
    shown: Option<String>,
    kept: HashMap<Option<String>, (patchwork_ui::editor::EditorDraft, Vec<Attachment>)>,
}

impl ChatDrafts {
    pub(crate) fn has_draft(&self, chat_id: &str) -> bool {
        self.kept
            .get(&Some(chat_id.to_owned()))
            .is_some_and(|(draft, atts)| !draft.text().trim().is_empty() || !atts.is_empty())
    }

    pub(crate) fn kept_chat_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .kept
            .iter()
            .filter_map(|(key, (draft, atts))| {
                let id = key.as_ref()?;
                (!draft.text().trim().is_empty() || !atts.is_empty()).then(|| id.clone())
            })
            .collect();
        ids.sort();
        ids
    }
}

impl Workspace {
    /// The open chat's queued messages, oldest first.
    pub(crate) fn queued(&self) -> Vec<&Message> {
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
    pub(crate) fn composer_draft(&self, cx: &App) -> Draft {
        self.composer.read(cx).draft(cx)
    }

    pub(crate) fn set_composer_draft(&self, draft: Draft, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |c, cx| c.set_draft(&draft.0, draft.1, cx));
    }

    pub(crate) fn restore_chat_drafts(&mut self) {
        let Some(raw) = self.core.state(DRAFTS_KEY) else {
            return;
        };
        let Ok(saved) = serde_json::from_str::<HashMap<String, String>>(&raw) else {
            return;
        };
        for (id, text) in saved {
            if !text.trim().is_empty() {
                self.chat_drafts.kept.insert(
                    Some(id),
                    (
                        patchwork_ui::editor::EditorDraft::from_text(text),
                        Vec::new(),
                    ),
                );
            }
        }
    }

    pub(crate) fn save_chat_drafts(&self, cx: &App) {
        let mut texts: HashMap<String, String> = HashMap::new();
        for (key, (draft, _)) in &self.chat_drafts.kept {
            if let Some(id) = key
                && !draft.text().trim().is_empty()
            {
                texts.insert(id.clone(), draft.text().to_owned());
            }
        }
        if let Some(open_id) = self.chat.as_ref().map(|c| &c.id) {
            let (text, _) = self.composer_draft(cx);
            if text.trim().is_empty() {
                texts.remove(open_id);
            } else {
                texts.insert(open_id.clone(), text);
            }
        }
        if let Ok(json) = serde_json::to_string(&texts)
            && let Err(e) = self.core.set_state(DRAFTS_KEY, &json)
        {
            log::warn!(error:% = e; "could not save chat drafts: {{error}}");
        }
    }

    pub(crate) fn has_chat_draft(&self, chat_id: &str, cx: &App) -> bool {
        if self.chat.as_ref().is_some_and(|c| c.id == chat_id) {
            let (text, atts) = self.composer_draft(cx);
            return !text.trim().is_empty() || !atts.is_empty();
        }
        self.chat_drafts.has_draft(chat_id)
    }

    pub(crate) fn draft_chat_ids(&self, cx: &App) -> Vec<String> {
        let mut ids = self.chat_drafts.kept_chat_ids();
        if let Some(open_id) = self.chat.as_ref().map(|c| &c.id) {
            let (text, atts) = self.composer_draft(cx);
            let has_open = !text.trim().is_empty() || !atts.is_empty();
            if has_open && !ids.iter().any(|id| id == open_id) {
                ids.push(open_id.clone());
                ids.sort();
            } else if !has_open {
                ids.retain(|id| id != open_id);
            }
        }
        ids
    }

    pub(crate) fn sync_chat_draft(&mut self, cx: &mut Context<Self>) {
        let open = |w: &Self| w.chat.as_ref().map(|t| t.id.clone());
        if self.chat_drafts.shown == open(self) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                let now = open(this);
                if this.chat_drafts.shown == now {
                    return;
                }
                let next = this.chat_drafts.kept.remove(&now).unwrap_or_default();
                let left = this.composer.update(cx, |c, cx| c.swap_draft(next, cx));
                let was = std::mem::replace(&mut this.chat_drafts.shown, now);
                if !left.0.is_empty() || !left.1.is_empty() {
                    this.chat_drafts.kept.insert(was, left);
                } else {
                    this.chat_drafts.kept.remove(&was);
                }
                this.save_chat_drafts(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn save_queued(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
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
    pub(crate) fn remove_queued(&mut self, id: &str, cx: &mut Context<Self>) {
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
        patchwork_ui::tasks::off_thread(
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

    pub(crate) fn steer_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| is_working(t)) else {
            return;
        };
        let (core, chat, id) = (Arc::clone(&self.core), chat.id.clone(), id.to_string());
        patchwork_ui::tasks::off_thread(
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
    pub(crate) fn steer_first_queued(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.queued().first().map(|m| m.id.clone()) else {
            return;
        };
        self.steer_queued(&id, cx);
    }

    /// Sends the queue on once no turn runs.
    pub(crate) fn resume_queued(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| !is_working(t)) else {
            return;
        };
        let (core, chat) = (Arc::clone(&self.core), chat.id.clone());
        patchwork_ui::tasks::off_thread(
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
