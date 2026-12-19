//! Sharing what is written in a chat's composer with the Patchwork, so the computer shows it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, AppContext as _, BorrowAppContext as _, Task};
use patchwork_protocol::Features;
use patchwork_protocol::chats::{Chat, NewChatParams, UpdateChatParams};
use patchwork_protocol::methods::{CreateChat, UpdateChat};

use crate::session::Session;
use crate::stores::Draft;

/// How long the composer rests before its text goes to the Patchwork.
const SEND_AFTER: Duration = Duration::from_millis(400);
/// How long a chat's text typed here outweighs the Patchwork's, which may not have it yet.
const TYPED_LASTS: Duration = Duration::from_secs(3);

/// Composer text not yet sent to the Patchwork.
#[derive(Debug, Default)]
pub(crate) struct DraftSync {
    /// The chat, `None` while it is being made, and its text.
    pending: Option<(Option<String>, String)>,
    timer: Option<Task<()>>,
    /// The text last typed in each chat, and when.
    typed: HashMap<String, (Option<String>, Instant)>,
}

impl DraftSync {
    fn type_in(&mut self, chat_id: &str, text: &str) {
        let now = Instant::now();
        self.typed
            .retain(|_, (_, at)| now.duration_since(*at) < TYPED_LASTS);
        let kept = (!text.trim().is_empty()).then(|| text.to_owned());
        self.typed.insert(chat_id.to_owned(), (kept, now));
    }

    /// Keeps the text just typed in `chat` over the Patchwork's, which may not have it yet.
    pub(crate) fn keep_typed(&self, chat: &mut Chat) {
        if let Some((text, at)) = self.typed.get(&chat.id)
            && at.elapsed() < TYPED_LASTS
        {
            chat.draft.clone_from(text);
        }
    }

    /// Forgets text waiting for chat `chat_id`, which was just sent.
    pub(crate) fn sent(&mut self, chat_id: &str) {
        self.pending
            .take_if(|(id, _)| id.as_deref() == Some(chat_id));
        self.type_in(chat_id, "");
    }
}

impl Session {
    /// Whether the Patchwork keeps the chats' composer text.
    #[must_use]
    pub fn shares_drafts(&self) -> bool {
        self.server
            .as_ref()
            .is_some_and(|s| s.capabilities.has_feature(Features::DRAFTS))
    }

    /// Keeps `text` as the open chat's draft, and sends it to the Patchwork once the composer
    /// rests. A chat being begun is made as soon as it holds text, so the computer lists it.
    pub fn set_draft(text: String, cx: &mut App) {
        if !Self::get(cx).shares_drafts() {
            return;
        }
        let (flush, begin) = cx.update_global::<Self, _>(|session, _| {
            let open = session.chats.open.clone();
            let making = matches!(session.drafts.pending, Some((None, _)));
            if open.is_none()
                && !making
                && (text.trim().is_empty() || session.chats.draft.is_none())
            {
                return (None, None);
            }
            let flush = session
                .drafts
                .pending
                .take()
                .filter(|(id, _)| id.is_some() && *id != open);
            if let Some(id) = &open {
                session.drafts.type_in(id, &text);
                let kept = (!text.trim().is_empty()).then(|| text.clone());
                session.chats.update(id, |c| c.draft = kept);
            }
            let begin = if open.is_none() && !making {
                session.chats.draft.take()
            } else {
                None
            };
            session.drafts.pending = Some((open, text));
            (flush, begin)
        });
        if let Some((Some(chat_id), text)) = flush {
            Self::send_draft_text(chat_id, text, cx);
        }
        if let Some(draft) = begin {
            Self::make_drafted_chat(draft, cx);
            return;
        }
        let timer = cx.spawn(async move |cx| {
            cx.background_executor().timer(SEND_AFTER).await;
            cx.update(Self::flush_draft);
        });
        cx.update_global::<Self, _>(|session, _| session.drafts.timer = Some(timer));
    }

    /// Sends the text waiting for a chat that is made.
    fn flush_draft(cx: &mut App) {
        let pending = cx.update_global::<Self, _>(|session, _| {
            session.drafts.pending.take_if(|(id, _)| id.is_some())
        });
        if let Some((Some(chat_id), text)) = pending {
            Self::send_draft_text(chat_id, text, cx);
        }
    }

    fn send_draft_text(chat_id: String, text: String, cx: &mut App) {
        let params = UpdateChatParams {
            chat_id,
            draft: Some(text),
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Makes the chat `draft` began, opens it unless another chat was opened since, and sends
    /// it the text typed meanwhile. When the Patchwork can't make it, the draft stays.
    fn make_drafted_chat(draft: Draft, cx: &mut App) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            cx.update_global::<Self, _>(|session, _| {
                session.drafts.pending = None;
                session.chats.draft.get_or_insert(draft);
            });
            return;
        };
        let params = NewChatParams {
            project_id: draft.project_id.clone(),
            folder_id: draft.folder_id.clone(),
            agent: draft.agent.clone(),
            model: draft.model.clone(),
            effort: draft.effort.clone(),
            ..NewChatParams::default()
        };
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<CreateChat>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                match answer {
                    Ok(chat) => {
                        let chat_id = chat.id.clone();
                        cx.update_global::<Self, _>(|session, _| {
                            session.made_from_draft(chat);
                            if let Some((made @ None, text)) = &mut session.drafts.pending {
                                *made = Some(chat_id.clone());
                                let text = text.clone();
                                session.drafts.type_in(&chat_id, &text);
                                let kept = (!text.trim().is_empty()).then_some(text);
                                session.chats.update(&chat_id, |c| c.draft = kept);
                            }
                        });
                        Self::flush_draft(cx);
                    }
                    Err(e) => {
                        cx.update_global::<Self, _>(|session, _| {
                            session.connection.error = Some(e.to_string());
                            session.drafts.pending = None;
                            if session.chats.open.is_none() {
                                session.chats.draft.get_or_insert(draft);
                            }
                        });
                    }
                }
            });
        })
        .detach();
    }
}
