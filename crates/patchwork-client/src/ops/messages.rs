//! Loading and closing the open chat's messages.

use std::sync::Arc;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::Features;
use patchwork_protocol::chats::ChatParams;
use patchwork_protocol::messages::{AttachmentParams, MessagePageParams};
use patchwork_protocol::methods::{GetAttachment, ListMessages, ListMessagesPage};

use crate::session::{Loaded, Session};
use crate::stores::HistoryMeta;
use crate::transport::ClientError;

/// Default number of messages requested per history page.
const MESSAGE_PAGE_LIMIT: usize = 40;
/// Soft response byte budget per history page so one huge turn does not stall the phone.
const MESSAGE_PAGE_MAX_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone)]
pub struct LoadedAttachment {
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachmentLoadError {
    Disconnected,
    Failed(String),
}

impl Session {
    /// Loads chat `chat_id`'s messages: the open chat shows them, and another keeps them for
    /// when it opens. Uses [`ListMessagesPage`] when the server advertises
    /// [`Features::PAGED_MESSAGES`], falling back to full [`ListMessages`] for older servers.
    pub(crate) fn load_messages(chat_id: String, cx: &mut App) {
        let supports_paged = {
            let session = Self::get(cx);
            if session.connection.transport.is_none() {
                return;
            }
            session.server.as_ref().is_some_and(|info| {
                info.capabilities
                    .features
                    .contains(Features::PAGED_MESSAGES)
            })
        };
        let already = cx.update_global::<Self, _>(|session, _| {
            !session.order.messages_loading.insert(chat_id.clone())
        });
        // The answer on its way brings the chat up to date, and the pushes since with it.
        if already {
            return;
        }
        let loaded = Loaded::Messages(chat_id.clone());
        if supports_paged {
            let params = MessagePageParams {
                chat_id: chat_id.clone(),
                before_id: None,
                limit: Some(MESSAGE_PAGE_LIMIT),
                max_bytes: Some(MESSAGE_PAGE_MAX_BYTES),
            };
            Self::load::<ListMessagesPage>(params, loaded, cx, move |session, answer| {
                session.order.messages_loading.remove(&chat_id);
                let (page, at) = match answer {
                    Ok(answer) => answer,
                    Err(e) => {
                        session.connection.error = Some(e.short());
                        return;
                    }
                };
                if session.order.is_behind_messages(at, &chat_id) {
                    return;
                }
                session.loaded_messages_at(&chat_id, at);
                if !session.is_archived(&chat_id) {
                    for message in &page.messages {
                        session.approvals.note(message);
                    }
                }
                let meta = HistoryMeta {
                    has_more: page.has_more,
                    next_before_id: page.next_before_id,
                    partial: page.partial,
                };
                if session.chats.is_open(&chat_id) {
                    session.messages.replace_open_page(page.messages, meta);
                } else {
                    session.messages.keep_page(&chat_id, page.messages, meta);
                }
            });
            return;
        }
        let params = ChatParams {
            chat_id: chat_id.clone(),
        };
        Self::load::<ListMessages>(params, loaded, cx, move |session, answer| {
            session.order.messages_loading.remove(&chat_id);
            let (messages, at) = match answer {
                Ok(answer) => answer,
                Err(e) => {
                    session.connection.error = Some(e.short());
                    return;
                }
            };
            if session.order.is_behind_messages(at, &chat_id) {
                return;
            }
            session.loaded_messages_at(&chat_id, at);
            if !session.is_archived(&chat_id) {
                for message in &messages {
                    session.approvals.note(message);
                }
            }
            if session.chats.is_open(&chat_id) {
                session.messages.replace_open(messages);
            } else {
                session.messages.keep(&chat_id, messages);
            }
        });
    }

    /// Loads the next older history page before the currently loaded oldest message of `chat_id`.
    pub fn load_older_messages(chat_id: String, cx: &mut App) {
        let before_id = {
            let session = Self::get(cx);
            if session.connection.transport.is_none()
                || !session.server.as_ref().is_some_and(|info| {
                    info.capabilities
                        .features
                        .contains(Features::PAGED_MESSAGES)
                })
                || !session.chats.is_open(&chat_id)
                || !session.messages.has_more
            {
                return;
            }
            let Some(cursor) = session.messages.next_before_id.clone() else {
                return;
            };
            cursor
        };
        let already = cx.update_global::<Self, _>(|session, _| {
            if !session.order.older_loading.insert(chat_id.clone()) {
                return true;
            }
            if session.chats.is_open(&chat_id) {
                session.messages.loading_older = true;
            }
            false
        });
        if already {
            return;
        }
        let params = MessagePageParams {
            chat_id: chat_id.clone(),
            before_id: Some(before_id),
            limit: Some(MESSAGE_PAGE_LIMIT),
            max_bytes: Some(MESSAGE_PAGE_MAX_BYTES),
        };
        Self::call_then::<ListMessagesPage>(params, cx, move |session, answer| {
            session.order.older_loading.remove(&chat_id);
            let is_open = session.chats.is_open(&chat_id);
            if is_open {
                session.messages.loading_older = false;
            }
            let page = match answer {
                Ok(page) => page,
                Err(e) => {
                    session.connection.error = Some(e.short());
                    return;
                }
            };
            if !session.is_archived(&chat_id) {
                for message in &page.messages {
                    session.approvals.note(message);
                }
            }
            let meta = HistoryMeta {
                has_more: page.has_more,
                next_before_id: page.next_before_id,
                partial: page.has_more,
            };
            session
                .messages
                .prepend_older_page(&chat_id, is_open, page.messages, meta);
        });
    }

    /// Closes the open chat, keeping its messages for when it opens again.
    pub fn close(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.draft = None;
            let was = session.chats.open.take();
            session.messages.switch(was.as_deref(), None);
        });
    }

    pub fn load_attachment(
        chat_id: String,
        message_id: String,
        index: usize,
        cx: &mut App,
        on_done: impl FnOnce(Result<LoadedAttachment, AttachmentLoadError>, &mut App) + 'static,
    ) -> bool {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return false;
        };
        let source = Arc::downgrade(&transport);
        let params = AttachmentParams {
            chat_id,
            message_id,
            index,
        };
        let task = cx.background_spawn(async move {
            let data = transport
                .call::<GetAttachment>(&params)
                .map_err(|err| match err {
                    ClientError::Closed(_) | ClientError::WebSocket(_) | ClientError::Io(_) => {
                        AttachmentLoadError::Disconnected
                    }
                    other => AttachmentLoadError::Failed(other.to_string()),
                })?;
            let bytes = BASE64_STANDARD
                .decode(&data.data)
                .map_err(|err| AttachmentLoadError::Failed(err.to_string()))?;
            Ok(LoadedAttachment {
                name: data.name,
                media_type: data.media_type,
                bytes,
                width: data.width,
                height: data.height,
            })
        });
        cx.spawn(async move |cx| {
            let result = task.await;
            cx.update(|cx| {
                let result = if Self::get(cx).connection.is_through(&source) {
                    result
                } else {
                    Err(AttachmentLoadError::Disconnected)
                };
                on_done(result, cx);
            });
        })
        .detach();
        true
    }
}
