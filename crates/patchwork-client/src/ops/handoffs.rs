//! Asking the Patchwork for the handoff brief of a chat brought into a message.

// Rust guideline compliant 2026-10-09

use std::time::Instant;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::Features;
use patchwork_protocol::chats::ChatParams;
use patchwork_protocol::methods::{GetHandoff, GetKeptHandoff};

use crate::session::Session;
use crate::stores::HandoffState;

/// Why a brief cannot be asked for while the phone is away from the computer.
const NOT_CONNECTED: &str = "Not connected to Patchwork on your computer";

impl Session {
    /// Whether the Patchwork writes handoff briefs.
    #[must_use]
    pub fn writes_handoffs(&self) -> bool {
        self.server
            .as_ref()
            .is_some_and(|s| s.capabilities.has_feature(Features::HANDOFFS))
    }

    /// Asks for the brief of chat `chat_id`, unless one is being written. The Patchwork keeps a
    /// written brief until the chat moves on, so asking again for one already ready is quick and
    /// brings a newer one when the chat has moved.
    pub fn load_handoff(chat_id: String, cx: &mut App) {
        if Self::get(cx).handoffs.is_writing(&chat_id) {
            return;
        }
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            cx.update_global::<Self, _>(|session, _| {
                session.handoffs.end_check(&chat_id);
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
                    // A brief written because a check found the last one no longer held is
                    // as new as the send waiting on it.
                    let checked = session.handoffs.end_check(&chat_id);
                    let state = match answer {
                        Ok(handoff) => {
                            if checked {
                                session.handoffs.mark_checked(chat_id.clone());
                            }
                            HandoffState::Ready(handoff)
                        }
                        Err(e) => HandoffState::Failed(e.to_string()),
                    };
                    session.handoffs.set(chat_id, state);
                });
            });
        })
        .detach();
    }

    /// Checks, for the send waiting on it, that the written brief of chat `chat_id` still holds:
    /// the chat has not moved on and the settings choose the same writer. When it does not, a
    /// new one is written, and the row shows it being written.
    pub fn check_handoff(chat_id: String, cx: &mut App) {
        let handoffs = &Self::get(cx).handoffs;
        if handoffs.is_checking(&chat_id)
            || !matches!(handoffs.get(&chat_id), Some(HandoffState::Ready(_)))
        {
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
        cx.update_global::<Self, _>(|session, _| session.handoffs.start_check(chat_id.clone()));
        let params = ChatParams {
            chat_id: chat_id.clone(),
        };
        let task = cx.background_spawn(async move { transport.call::<GetKeptHandoff>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                let rewrite = cx.update_global::<Self, _>(|session, _| {
                    let handoffs = &mut session.handoffs;
                    // A send given back, or a chat taken out, no longer wants the check.
                    let ready = matches!(handoffs.get(&chat_id), Some(HandoffState::Ready(_)));
                    if !handoffs.is_checking(&chat_id) || !ready {
                        handoffs.end_check(&chat_id);
                        return false;
                    }
                    match answer {
                        Ok(Some(handoff)) => {
                            handoffs.end_check(&chat_id);
                            handoffs.set(chat_id.clone(), HandoffState::Ready(handoff));
                            handoffs.mark_checked(chat_id.clone());
                            false
                        }
                        // The check stays open, so the brief written now counts as checked.
                        Ok(None) => true,
                        Err(e) => {
                            handoffs.end_check(&chat_id);
                            handoffs.set(chat_id.clone(), HandoffState::Failed(e.to_string()));
                            false
                        }
                    }
                });
                if rewrite {
                    Self::load_handoff(chat_id, cx);
                }
            });
        })
        .detach();
    }

    /// Forgets the checks made for a send, once it went out or was given back to edit.
    pub fn forget_handoff_checks(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| session.handoffs.forget_checks());
    }
}
