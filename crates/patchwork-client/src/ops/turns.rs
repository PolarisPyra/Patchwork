//! Drafting, sending, steering and stopping turns.

use std::sync::Arc;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::chats::{Chat, ChatParams, NewChatParams};
use patchwork_protocol::methods::{CreateChat, SendTurn, SteerTurn, StopTurn, UnqueueTurn};
use patchwork_protocol::turns::{QueuedParams, SendParams, Upload};

use crate::session::Session;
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

    /// Sends `text` to the open chat, with `files`, each a name and what it holds. While a turn
    /// runs it steers that turn, or with `queue` waits for it to end.
    pub fn send(text: String, files: Vec<(String, Vec<u8>)>, queue: bool, cx: &mut App) {
        let _ = Self::send_checked(text, files, queue, cx, |_, _| {});
    }

    pub fn send_checked(
        text: String,
        files: Vec<(String, Vec<u8>)>,
        queue: bool,
        cx: &mut App,
        on_fail: impl FnOnce(String, &mut App) + 'static,
    ) -> bool {
        use base64::Engine as _;
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            cx.update_global::<Self, _>(|session, _| {
                session.connection.error = Some("Not connected".into());
            });
            on_fail("Not connected".into(), cx);
            return false;
        };
        let uploads = files
            .into_iter()
            .map(|(name, bytes)| Upload {
                name,
                data: base64::prelude::BASE64_STANDARD.encode(bytes),
            })
            .collect();
        let chats = &Self::get(cx).chats;
        let Some(chat_id) = chats.open.clone() else {
            if let Some(draft) = chats.draft.clone() {
                Self::send_draft(draft, text, uploads, cx, on_fail);
                return true;
            }
            on_fail("No active chat".into(), cx);
            return false;
        };
        let params = SendParams {
            chat_id,
            text,
            uploads,
            queue,
        };
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<SendTurn>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                if let Err(e) = answer {
                    let message = e.to_string();
                    cx.update_global::<Self, _>(|session, _| {
                        session.connection.error = Some(message.clone());
                    });
                    on_fail(message, cx);
                }
            });
        })
        .detach();
        true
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
        cx.update_global::<Self, _>(|session, _| session.chats.draft = None);
        let params = NewChatParams {
            project_id: draft.project_id.clone(),
            folder_id: draft.folder_id.clone(),
            agent: draft.agent.clone(),
            model: draft.model.clone(),
            effort: draft.effort.clone(),
            ..NewChatParams::default()
        };
        let source = Arc::downgrade(&transport);
        let create_transport = Arc::clone(&transport);
        let task = cx.background_spawn(async move { create_transport.call::<CreateChat>(&params) });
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
                        });
                        let params = SendParams {
                            chat_id,
                            text,
                            uploads,
                            queue: false,
                        };
                        let send_task =
                            cx.background_spawn(async move { transport.call::<SendTurn>(&params) });
                        cx.spawn(async move |cx| {
                            let sent = send_task.await;
                            cx.update(|cx| {
                                if !Self::get(cx).connection.is_through(&source) {
                                    return;
                                }
                                if let Err(e) = sent {
                                    let message = e.to_string();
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
