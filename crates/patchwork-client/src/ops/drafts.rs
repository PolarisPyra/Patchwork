//! Sharing what is written in a chat's composer with the Patchwork, so the computer shows it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{App, AppContext as _, BorrowAppContext as _, Task};
use patchwork_protocol::Features;
use patchwork_protocol::chats::{Chat, ChatMention, UpdateChatParams};
use patchwork_protocol::methods::{CreateChat, UpdateChat};
use patchwork_protocol::turns::Upload;

use crate::session::Session;
use crate::stores::Draft;

/// How long the composer rests before its text goes to the Patchwork.
const SEND_AFTER: Duration = Duration::from_millis(400);
/// How long a chat's text typed here outweighs the Patchwork's, which may not have it yet.
const TYPED_LASTS: Duration = Duration::from_secs(3);

/// A composer's text and the chats it brings in.
type Written = (String, Vec<ChatMention>);

/// The callback a failed send runs.
pub(crate) type SendFailure = Box<dyn FnOnce(String, &mut App)>;

/// A send waiting for the chat its draft is creating to exist.
pub(crate) struct PendingSend {
    pub(crate) text: String,
    pub(crate) uploads: Vec<Upload>,
    pub(crate) queue: bool,
    pub(crate) on_fail: SendFailure,
}

impl std::fmt::Debug for PendingSend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingSend")
            .field("text", &self.text)
            .field("queue", &self.queue)
            .finish_non_exhaustive()
    }
}

/// Composer text not yet sent to the Patchwork.
#[derive(Debug, Default)]
pub(crate) struct DraftSync {
    /// The chat, `None` while it is being made, and what is written in it.
    pending: Option<(Option<String>, Written)>,
    /// The draft whose chat creation is in flight.
    pub(crate) creating: Option<Draft>,
    /// A send held until the chat being created is ready.
    pub(crate) pending_send: Option<PendingSend>,
    timer: Option<Task<()>>,
    /// What was last typed in each chat, `None` once cleared, and when.
    typed: HashMap<String, (Option<Written>, Instant)>,
}

impl DraftSync {
    fn type_in(&mut self, chat_id: &str, written: &Written) {
        let now = Instant::now();
        self.typed
            .retain(|_, (_, at)| now.duration_since(*at) < TYPED_LASTS);
        let kept = (!written.0.trim().is_empty()).then(|| written.clone());
        self.typed.insert(chat_id.to_owned(), (kept, now));
    }

    /// Keeps what was just typed in `chat` over the Patchwork's, which may not have it yet.
    pub(crate) fn keep_typed(&self, chat: &mut Chat) {
        if let Some((written, at)) = self.typed.get(&chat.id)
            && at.elapsed() < TYPED_LASTS
        {
            put(chat, written.clone());
        }
    }

    /// Forgets text waiting for chat `chat_id`, which was just sent.
    pub(crate) fn sent(&mut self, chat_id: &str) {
        self.pending
            .take_if(|(id, _)| id.as_deref() == Some(chat_id));
        self.type_in(chat_id, &Written::default());
    }
}

/// Shows `written` as `chat`'s draft; `None` clears it.
fn put(chat: &mut Chat, written: Option<Written>) {
    let (text, mentions) = written
        .filter(|(text, _)| !text.trim().is_empty())
        .map_or((None, Vec::new()), |(text, mentions)| {
            (Some(text), mentions)
        });
    chat.draft = text;
    chat.draft_mentions = mentions;
}

impl Session {
    /// Whether the Patchwork keeps the chats' composer text.
    #[must_use]
    pub fn shares_drafts(&self) -> bool {
        self.server
            .as_ref()
            .is_some_and(|s| s.capabilities.has_feature(Features::DRAFTS))
    }

    /// Keeps `text` as the open chat's draft, with the chats it brings in, and sends both to
    /// the Patchwork once the composer rests.
    ///
    /// `mentions` holds only the chats the text still names. A chat being begun is made as soon
    /// as it holds text, so the computer lists it.
    pub fn set_draft(text: String, mentions: Vec<ChatMention>, cx: &mut App) {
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
            let written = (text, mentions);
            if let Some(id) = &open {
                session.drafts.type_in(id, &written);
                session.chats.update(id, |c| put(c, Some(written.clone())));
            }
            let begin = if open.is_none() && !making {
                let draft = session.chats.draft.take();
                session.drafts.creating.clone_from(&draft);
                draft
            } else {
                None
            };
            session.drafts.pending = Some((open, written));
            (flush, begin)
        });
        if let Some((Some(chat_id), written)) = flush {
            Self::send_draft_text(chat_id, written, cx);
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
        if let Some((Some(chat_id), written)) = pending {
            Self::send_draft_text(chat_id, written, cx);
        }
    }

    fn send_draft_text(chat_id: String, (text, mentions): Written, cx: &mut App) {
        let params = UpdateChatParams {
            chat_id,
            draft: Some(text),
            draft_mentions: Some(mentions),
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Makes the chat `draft` began, opens it unless another chat was opened since, and sends
    /// it the text typed meanwhile. When the Patchwork can't make it, the draft stays.
    fn make_drafted_chat(draft: Draft, cx: &mut App) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            let pending = cx.update_global::<Self, _>(|session, _| {
                session.drafts.pending = None;
                session.drafts.creating = None;
                session.chats.draft.get_or_insert(draft);
                session.drafts.pending_send.take()
            });
            if let Some(pending) = pending {
                (pending.on_fail)("Not connected".into(), cx);
            }
            return;
        };
        let params = draft.new_chat_params();
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<CreateChat>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    let pending = cx.update_global::<Self, _>(|session, _| {
                        session.drafts.creating = None;
                        session.drafts.pending_send.take()
                    });
                    if let Some(pending) = pending {
                        (pending.on_fail)("Connection changed".into(), cx);
                    }
                    return;
                }
                match answer {
                    Ok(chat) => {
                        let chat_id = chat.id.clone();
                        cx.update_global::<Self, _>(|session, _| {
                            session.drafts.creating = None;
                            session.made_from_draft(chat);
                            if let Some((made @ None, written)) = &mut session.drafts.pending {
                                *made = Some(chat_id.clone());
                                let written = written.clone();
                                session.drafts.type_in(&chat_id, &written);
                                session.chats.update(&chat_id, |c| put(c, Some(written)));
                            }
                        });
                        Self::sync_chat_subscription(cx);
                        Self::flush_draft(cx);
                        let pending = cx.update_global::<Self, _>(|session, _| {
                            session.drafts.pending_send.take()
                        });
                        if let Some(pending) = pending {
                            Self::send_in_chat(
                                chat_id,
                                pending.text,
                                pending.uploads,
                                pending.queue,
                                cx,
                                pending.on_fail,
                            );
                        }
                    }
                    Err(e) => {
                        let message = e.to_string();
                        let pending = cx.update_global::<Self, _>(|session, _| {
                            session.connection.error = Some(message.clone());
                            session.drafts.pending = None;
                            session.drafts.creating = None;
                            if session.chats.open.is_none() {
                                session.chats.draft.get_or_insert(draft);
                            }
                            session.drafts.pending_send.take()
                        });
                        if let Some(pending) = pending {
                            (pending.on_fail)(message, cx);
                        }
                    }
                }
            });
        })
        .detach();
    }
}
