//! Loading and closing the open chat's messages.

use std::sync::Arc;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::chats::ChatParams;
use patchwork_protocol::messages::AttachmentParams;
use patchwork_protocol::methods::{GetAttachment, ListMessages};

use crate::session::{Loaded, Session};
use crate::transport::ClientError;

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
    /// when it opens.
    pub(crate) fn load_messages(chat_id: String, cx: &mut App) {
        if Self::get(cx).connection.transport.is_none() {
            return;
        }
        let already = cx.update_global::<Self, _>(|session, _| {
            !session.order.messages_loading.insert(chat_id.clone())
        });
        // The answer on its way brings the chat up to date, and the pushes since with it.
        if already {
            return;
        }
        let target = Self::get(cx)
            .sync_target
            .as_ref()
            .map(|(generation, versions)| (generation.clone(), versions.chats));
        let params = ChatParams {
            chat_id: chat_id.clone(),
        };
        let loaded = Loaded::Messages(chat_id.clone());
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
                if let Some((generation, version)) = target {
                    session.commit_sync(&generation, |cp| {
                        cp.open_messages = Some((chat_id.clone(), version));
                    });
                }
            } else {
                session.messages.keep(&chat_id, messages);
            }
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
