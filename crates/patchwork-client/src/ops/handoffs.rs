//! Asking the Patchwork for the handoff brief of a chat brought into a message.

// Rust guideline compliant 2026-10-09

use std::time::Instant;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::chats::ChatParams;
use patchwork_protocol::methods::GetHandoff;

use crate::session::Session;
use crate::stores::HandoffState;

/// Why a brief cannot be asked for while the phone is away from the computer.
const NOT_CONNECTED: &str = "Not connected to Patchwork on your computer";

impl Session {
    /// Asks for the brief of chat `chat_id`, unless one is being written. The Patchwork keeps a
    /// written brief until the chat moves on, so asking again for one already ready is quick and
    /// brings a newer one when the chat has moved.
    pub fn load_handoff(chat_id: String, cx: &mut App) {
        if Self::get(cx).handoffs.is_writing(&chat_id) {
            return;
        }
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            cx.update_global::<Self, _>(|session, _| {
                session
                    .handoffs
                    .set(chat_id, HandoffState::Failed(NOT_CONNECTED.into()));
            });
            return;
        };
        cx.update_global::<Self, _>(|session, _| {
            session.handoffs.set(
                chat_id.clone(),
                HandoffState::Writing {
                    since: Instant::now(),
                },
            );
        });
        let params = ChatParams {
            chat_id: chat_id.clone(),
        };
        let task = cx.background_spawn(async move { transport.call::<GetHandoff>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            // Taken whichever connection it came through: the brief is the same computer's, and
            // the row waiting on it must not wait for good.
            cx.update(|cx| {
                cx.update_global::<Self, _>(|session, _| {
                    let state = match answer {
                        Ok(handoff) => HandoffState::Ready(handoff),
                        Err(e) => HandoffState::Failed(e.to_string()),
                    };
                    session.handoffs.set(chat_id, state);
                });
            });
        })
        .detach();
    }
}
