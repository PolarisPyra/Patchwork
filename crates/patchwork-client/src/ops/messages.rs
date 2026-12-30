//! Loading and closing the open chat's messages.

use std::sync::Arc;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::Features;
use patchwork_protocol::chats::ChatParams;
use patchwork_protocol::messages::AttachmentParams;
use patchwork_protocol::methods::{GetAttachment, ListMessages};

use crate::session::{Loaded, Session};
use crate::transport::{ClientError, RemoteTransport};

/// Default longest-side pixel bound for inline chat image thumbnails.
pub const INLINE_THUMBNAIL_MAX_DIMENSION: u32 = 720;

#[derive(Debug, Clone)]
pub struct LoadedAttachment {
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub is_thumbnail: bool,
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

    /// Loads a bounded inline thumbnail for chat display, using the binary `GET /attachment`
    /// endpoint when supported and falling back to legacy `messages.attachment` on older servers.
    pub fn load_attachment_thumbnail(
        chat_id: String,
        message_id: String,
        index: usize,
        max_dimension: u32,
        cx: &mut App,
        on_done: impl FnOnce(Result<LoadedAttachment, AttachmentLoadError>, &mut App) + 'static,
    ) -> bool {
        Self::load_attachment_with(chat_id, message_id, index, Some(max_dimension), cx, on_done)
    }

    /// Loads the full original image attachment, streaming binary bytes over `GET /attachment`
    /// when supported so large files never block the WebSocket RPC loop.
    pub fn load_attachment(
        chat_id: String,
        message_id: String,
        index: usize,
        cx: &mut App,
        on_done: impl FnOnce(Result<LoadedAttachment, AttachmentLoadError>, &mut App) + 'static,
    ) -> bool {
        Self::load_attachment_with(chat_id, message_id, index, None, cx, on_done)
    }

    fn load_attachment_with(
        chat_id: String,
        message_id: String,
        index: usize,
        max_dimension: Option<u32>,
        cx: &mut App,
        on_done: impl FnOnce(Result<LoadedAttachment, AttachmentLoadError>, &mut App) + 'static,
    ) -> bool {
        let session = Self::get(cx);
        let Some(transport) = session.connection.transport.clone() else {
            return false;
        };
        let supports_thumbs = session
            .server
            .as_ref()
            .is_some_and(|s| s.capabilities.has_feature(Features::ATTACHMENT_THUMBS));
        let http_target = supports_thumbs
            .then(|| session.connection.saved())
            .flatten()
            .map(|(url, token)| (url.to_string(), token.to_string()));
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move {
            if let Some((base_url, token)) = http_target {
                match RemoteTransport::fetch_attachment_binary(
                    &base_url,
                    &token,
                    &chat_id,
                    &message_id,
                    index,
                    max_dimension,
                ) {
                    Ok(binary) => {
                        return Ok(LoadedAttachment {
                            name: String::new(),
                            media_type: binary.media_type,
                            bytes: binary.bytes,
                            width: binary.width,
                            height: binary.height,
                            is_thumbnail: binary.thumbnail,
                        });
                    }
                    // Fall back to RPC only if an intermediary does not forward `/attachment`.
                    Err(ClientError::HttpStatus {
                        status: 404 | 405, ..
                    }) => {}
                    Err(err) => return Err(map_attachment_error(err)),
                }
            }
            let params = AttachmentParams {
                chat_id,
                message_id,
                index,
                max_dimension: supports_thumbs.then_some(max_dimension).flatten(),
            };
            let data = transport
                .call::<GetAttachment>(&params)
                .map_err(map_attachment_error)?;
            let bytes = BASE64_STANDARD
                .decode(&data.data)
                .map_err(|err| AttachmentLoadError::Failed(err.to_string()))?;
            Ok(LoadedAttachment {
                name: data.name,
                media_type: data.media_type,
                bytes,
                width: data.width,
                height: data.height,
                is_thumbnail: data.thumbnail,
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

fn map_attachment_error(err: ClientError) -> AttachmentLoadError {
    match err {
        ClientError::Closed(_)
        | ClientError::WebSocket(_)
        | ClientError::Io(_)
        | ClientError::Http(_) => AttachmentLoadError::Disconnected,
        other => AttachmentLoadError::Failed(other.to_string()),
    }
}
