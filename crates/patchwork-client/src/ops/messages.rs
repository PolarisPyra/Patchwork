//! Loading and closing the open chat's messages.

// Rust guideline compliant 2026-10-09

use gpui::{App, BorrowAppContext as _};
use patchwork_protocol::chats::ChatParams;
use patchwork_protocol::methods::ListMessages;

use crate::session::{Loaded, Session};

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
        let params = ChatParams {
            chat_id: chat_id.clone(),
        };
        let loaded = Loaded::Messages(chat_id.clone());
        Self::load::<ListMessages>(params, loaded, cx, move |session, answer| {
            session.order.messages_loading.remove(&chat_id);
            let (messages, at) = match answer {
                Ok(answer) => answer,
                Err(e) => {
                    session.connection.error = Some(e.to_string());
                    return;
                }
            };
            if session.order.is_behind_messages(at, &chat_id) {
                return;
            }
            session.loaded_messages_at(&chat_id, at);
            for message in &messages {
                session.approvals.note(message);
            }
            if session.chats.is_open(&chat_id) {
                session.messages.replace_open(messages);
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
}
