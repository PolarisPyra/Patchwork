//! Drafting, sending, steering and stopping turns.

use std::sync::Arc;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::chats::{Chat, ChatParams};
use patchwork_protocol::methods::{CreateChat, SendTurn, SteerTurn, StopTurn, UnqueueTurn};
use patchwork_protocol::turns::{QueuedParams, SendParams, Upload};

use crate::session::Session;
use crate::transport::ClientError;
use crate::stores::Draft;

impl Session {
    /// Begins a chat in project `project_id`, or in none, closing the open chat.
    ///
    /// The Patchwork makes the chat when its first message is sent, so a new chat left empty
    /// leaves nothing in the list.
    pub fn start_draft(project_id: Option<String>, folder_id: Option<String>, cx: &mut App) {
        let folder_id = if project_id.is_some() {
            folder_id
        } else {
            None
        };
        cx.update_global::<Self, _>(|session, _| {
            let was = session.chats.open.take();
            session.messages.switch(was.as_deref(), None);
            let picked = session.chats.draft.take().unwrap_or_default();
            session.chats.draft = Some(Draft {
                project_id,
                folder_id,
                agent: picked.agent,
                model: picked.model,
                effort: picked.effort,
            });
        });
        Self::sync_chat_subscription(cx);
    }

    pub fn pick_draft_location(
        project_id: Option<String>,
        folder_id: Option<String>,
        cx: &mut App,
    ) {
        let folder_id = if project_id.is_some() {
            folder_id
        } else {
            None
        };
        cx.update_global::<Self, _>(|session, _| {
            if let Some(draft) = session.chats.draft.as_mut() {
                draft.project_id = project_id;
                draft.folder_id = folder_id;
            }
        });
    }

    pub fn send_checked(
        text: String,
        files: Vec<(String, Vec<u8>)>,
        queue: bool,
        cx: &mut App,
        on_fail: impl FnOnce(String, &mut App) + 'static,
    ) -> bool {
        use base64::Engine as _;
        if Self::get(cx).connection.transport.is_none() {
            cx.update_global::<Self, _>(|session, _| {
                session.connection.error = Some("Not connected".into());
            });
            on_fail("Not connected".into(), cx);
            return false;
        }
        let uploads = files
            .into_iter()
            .map(|(name, bytes)| Upload {
                name,
                data: base64::prelude::BASE64_STANDARD.encode(bytes),
            })
            .collect();
        let (open, draft, creating) = {
            let session = Self::get(cx);
            (
                session.chats.open.clone(),
                session.chats.draft.clone(),
                session.drafts.creating.is_some(),
            )
        };
        let Some(chat_id) = open else {
            if let Some(draft) = draft {
                Self::send_draft(draft, text, uploads, cx, on_fail);
                return true;
            }
            if creating {
                cx.update_global::<Self, _>(|session, _| {
                    session.drafts.pending_send = Some(crate::ops::PendingSend {
                        text,
                        uploads,
                        queue,
                        on_fail: Box::new(on_fail),
                    });
                });
                return true;
            }
            on_fail("No active chat".into(), cx);
            return false;
        };
        Self::send_in_chat(chat_id, text, uploads, queue, cx, on_fail)
    }

    /// Starts a send to an existing chat, clearing its shared draft first.
    pub(crate) fn send_in_chat(
        chat_id: String,
        text: String,
        uploads: Vec<Upload>,
        queue: bool,
        cx: &mut App,
        on_fail: impl FnOnce(String, &mut App) + 'static,
    ) -> bool {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            on_fail("Not connected".into(), cx);
            return false;
        };
        cx.update_global::<Self, _>(|session, _| {
            session.active_sends += 1;
            session.drafts.sent(&chat_id);
            session.chats.update(&chat_id, |c| {
                c.draft = None;
                c.draft_mentions.clear();
            });
        });
        let params = Self::with_send_id(
            SendParams {
                chat_id,
                text,
                uploads,
                queue,
                send_id: None,
            },
            cx,
        );
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move {
            let answer = transport.call::<SendTurn>(&params);
            (answer.map(drop), params)
        });
        cx.spawn(async move |cx| {
            let (answer, params) = task.await;
            cx.update(|cx| {
                cx.update_global::<Self, _>(|session, _| {
                    session.active_sends = session.active_sends.saturating_sub(1);
                });
                if let Err(message) = Self::sent(answer, params, cx) {
                    if Self::get(cx).connection.is_through(&source) {
                        cx.update_global::<Self, _>(|session, _| {
                            session.connection.error = Some(message.clone());
                        });
                    }
                    on_fail(message, cx);
                }
            });
        })
        .detach();
        true
    }

    /// `params` with the id of the failed send they repeat, or with a new one.
    fn with_send_id(mut params: SendParams, cx: &App) -> SendParams {
        let repeated = Self::get(cx)
            .unsent
            .as_ref()
            .filter(|unsent| {
                unsent.chat_id == params.chat_id
                    && unsent.text == params.text
                    && unsent.uploads == params.uploads
            })
            .and_then(|unsent| unsent.send_id.clone());
        params.send_id = Some(repeated.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()));
        params
    }

    /// Notes how the send of `params` went: one that failed is kept, so sending it again reuses
    /// its id, and the message it failed with is returned.
    fn sent(
        answer: Result<(), ClientError>,
        params: SendParams,
        cx: &mut App,
    ) -> Result<(), String> {
        cx.update_global::<Self, _>(|session, _| match answer {
            Ok(()) => {
                if session
                    .unsent
                    .as_ref()
                    .is_some_and(|unsent| unsent.send_id == params.send_id)
                {
                    session.unsent = None;
                }
                Ok(())
            }
            Err(e) => {
                session.unsent = Some(params);
                Err(e.to_string())
            }
        })
    }

    /// Makes the chat `draft` began and sends `text` with `uploads` as its first message.
    ///
    /// The made chat opens unless another was opened meanwhile. When the Patchwork can't make
    /// it, the draft stays, so the next send tries again.
    fn send_draft(
        draft: Draft,
        text: String,
        uploads: Vec<Upload>,
        cx: &mut App,
        on_fail: impl FnOnce(String, &mut App) + 'static,
    ) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            on_fail("Not connected".into(), cx);
            return;
        };
        // Taken now, so a second send while the first is on its way makes no second chat.
        cx.update_global::<Self, _>(|session, _| {
            session.active_sends += 1;
            session.chats.draft = None;
        });
        let params = draft.new_chat_params();
        let source = Arc::downgrade(&transport);
        let create_transport = Arc::clone(&transport);
        let task = cx.background_spawn(async move { create_transport.call::<CreateChat>(&params) });
        let draft_for_send = draft.clone();
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    cx.update_global::<Self, _>(|session, _| {
                        session.active_sends = session.active_sends.saturating_sub(1);
                        if session.chats.open.is_none() && session.chats.draft.is_none() {
                            session.chats.draft = Some(draft.clone());
                        }
                    });
                    on_fail("Connection changed".into(), cx);
                    return;
                }
                match answer {
                    Ok(chat) => {
                        let chat_id = chat.id.clone();
                        cx.update_global::<Self, _>(|session, _| {
                            session.made_from_draft(chat);
                        });
                        Self::sync_chat_subscription(cx);
                        let params = Self::with_send_id(
                            SendParams {
                                chat_id,
                                text,
                                uploads,
                                queue: false,
                                send_id: None,
                            },
                            cx,
                        );
                        let send_task = cx.background_spawn(async move {
                            let answer = transport.call::<SendTurn>(&params);
                            (answer.map(drop), params)
                        });
                        cx.spawn(async move |cx| {
                            let (answer, params) = send_task.await;
                            cx.update(|cx| {
                                cx.update_global::<Self, _>(|session, _| {
                                    session.active_sends = session.active_sends.saturating_sub(1);
                                });
                                let sent = Self::sent(answer, params, cx);
                                if !Self::get(cx).connection.is_through(&source) {
                                    cx.update_global::<Self, _>(|session, _| {
                                        if session.chats.open.is_none()
                                            && session.chats.draft.is_none()
                                        {
                                            session.chats.draft = Some(draft_for_send);
                                        }
                                    });
                                    on_fail("Connection changed".into(), cx);
                                    return;
                                }
                                if let Err(message) = sent {
                                    cx.update_global::<Self, _>(|session, _| {
                                        session.connection.error = Some(message.clone());
                                    });
                                    on_fail(message, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    Err(e) => {
                        let message = e.to_string();
                        cx.update_global::<Self, _>(|session, _| {
                            session.active_sends = session.active_sends.saturating_sub(1);
                            session.connection.error = Some(message.clone());
                            if session.chats.open.is_none() {
                                session.chats.draft.get_or_insert(draft);
                            }
                        });
                        on_fail(message, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// Lists `chat`, just made from a draft, and opens it unless another chat was opened since.
    pub(crate) fn made_from_draft(&mut self, chat: Chat) {
        if self.chats.open.is_none() {
            self.chats.open = Some(chat.id.clone());
            self.messages.switch(None, Some(&chat.id));
        }
        self.chats.upsert(chat);
    }

    /// Sends the open chat's queued message `message_id` into its running turn now.
    pub fn steer(message_id: String, cx: &mut App) {
        let Some(chat_id) = Self::get(cx).chats.open.clone() else {
            return;
        };
        Self::call::<SteerTurn>(
            QueuedParams {
                chat_id,
                message_id,
            },
            cx,
            |_, ()| {},
        );
    }

    /// Takes the open chat's queued message `message_id` back before the agent sees it.
    pub fn unqueue(message_id: String, cx: &mut App) {
        let Some(chat_id) = Self::get(cx).chats.open.clone() else {
            return;
        };
        Self::call::<UnqueueTurn>(
            QueuedParams {
                chat_id,
                message_id,
            },
            cx,
            |_, ()| {},
        );
    }

    /// Stops the open chat's turn.
    pub fn stop(cx: &mut App) {
        let Some(chat_id) = Self::get(cx).chats.open.clone() else {
            return;
        };
        Self::call::<StopTurn>(ChatParams { chat_id }, cx, |_, ()| {});
    }
}
