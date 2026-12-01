//! The client store: a Patchwork's projects and chats, the open chat's messages, the approvals
//! waiting, the paired devices, and how the connection stands, kept current from a [`Transport`].

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{App, AppContext as _, BorrowAppContext as _, Global};
use patchwork_protocol::Method;
use patchwork_protocol::NoParams;
use patchwork_protocol::app::ServerInfo;
use patchwork_protocol::app::ProjectParams;
use patchwork_protocol::chats::{ArchiveParams, ChatParams, NewChatParams};
use patchwork_protocol::devices::DeviceParams;
use patchwork_protocol::methods::{
    AnswerApproval, ArchiveChat, CreateChat, DeleteChat, GetServerInfo, ListChats, ListDevices,
    ListMessages, ListProjects, RemoveProject, RevokeDevice, SendTurn, SteerTurn, StopTurn,
    UnqueueTurn,
};
use patchwork_protocol::pushes::Push;
use patchwork_protocol::turns::{AnswerParams, QueuedParams, SendParams, Upload};

use crate::stores::{
    ApprovalsStore, ChatsStore, ConnectionState, DevicesStore, MessagesStore, Pairing,
    PendingApproval, RemoteProjectsStore,
};
use crate::transport::{ClientError, RemoteTransport, Transport};

/// How often the session looks whether its socket closed, and waits between tries to open it
/// again.
const RECONNECT_EVERY: Duration = Duration::from_secs(3);

/// A Patchwork as a client sees it, reached through a [`Transport`]. A GPUI global: screens
/// observe it with `cx.observe_global::<Session>`.
#[derive(Debug, Default)]
pub struct Session {
    /// The transport, how pairing stands, and the last call that failed.
    pub connection: ConnectionState,
    /// Every project, in sidebar order.
    pub projects: RemoteProjectsStore,
    /// Every chat, and which one is open.
    pub chats: ChatsStore,
    /// The open chat's messages.
    pub messages: MessagesStore,
    /// The approvals the agents wait on.
    pub approvals: ApprovalsStore,
    /// The devices paired with the Patchwork, once Settings loads them.
    pub devices: DevicesStore,
    /// The Patchwork's version and platform, once Settings loads them.
    pub server: Option<ServerInfo>,
}

impl Global for Session {}

impl Session {
    /// Sets up an empty session; call once at startup, before any screen reads it.
    pub fn init(cx: &mut App) {
        cx.set_global(Self::default());
    }

    /// The session.
    #[must_use]
    pub fn get(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Takes answers and pushes from `transport`, reached at `address`, and loads its projects,
    /// its chats and the open chat's messages. With the device's `token`, it connects again
    /// whenever the socket closes.
    pub fn connect(
        transport: Arc<dyn Transport>,
        address: String,
        token: Option<String>,
        cx: &mut App,
    ) {
        let (pushes, mut received) = mpsc::unbounded::<Push>();
        transport.subscribe(Box::new(move |push| {
            let _ = pushes.unbounded_send(push);
        }));
        // Weak, so the transport and its socket go once the session lets go of them.
        let source = Arc::downgrade(&transport);
        cx.spawn(async move |cx| {
            while let Some(push) = received.next().await {
                cx.update(|cx| {
                    // A transport the session let go of, as when the phone unpaired, changes
                    // nothing any more.
                    if Self::get(cx).connection.is_through(&source) {
                        cx.update_global::<Self, _>(|session, _| session.apply(push));
                    }
                });
            }
        })
        .detach();
        if token.is_some() {
            Self::watch(Arc::clone(&transport), cx);
        }
        cx.update_global::<Self, _>(|session, _| {
            session.connection.transport = Some(transport);
            session.connection.token = token;
            session.connection.pairing = Pairing::Connected(address);
            session.connection.error = None;
        });
        Self::reload(cx);
    }

    /// Claims pairing `code` at `address` as the device `name`, then connects with the token it
    /// gets. [`ConnectionState::saved`] has the token after, for the app to keep.
    pub fn pair(address: String, code: String, name: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.connection.pairing = Pairing::Connecting;
        });
        let task = cx.background_spawn({
            let address = address.clone();
            async move {
                let claimed = RemoteTransport::pair(&address, &code, &name, std::env::consts::OS)?;
                let transport = RemoteTransport::connect(&address, &claimed.token)?;
                Ok::<_, ClientError>((transport, claimed.token))
            }
        });
        cx.spawn(async move |cx| {
            let connected = task.await;
            cx.update(|cx| match connected {
                Ok((transport, token)) => {
                    Self::connect(Arc::new(transport), address, Some(token), cx);
                }
                Err(e) => cx.update_global::<Self, _>(|session, _| {
                    // Claiming a code is refused with the computer's own reason, such as a
                    // wrong code, which is already worded for people.
                    session.connection.pairing = Pairing::Failed(match e {
                        ClientError::Unauthorized(reason) => reason,
                        e => e.explain(&address),
                    });
                }),
            });
        })
        .detach();
    }

    /// Connects to `address` with the `token` an earlier pairing got, without a new code.
    pub fn resume(address: String, token: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.connection.pairing = Pairing::Connecting;
        });
        let task = cx.background_spawn({
            let address = address.clone();
            let token = token.clone();
            async move { RemoteTransport::connect(&address, &token) }
        });
        cx.spawn(async move |cx| {
            let connected = task.await;
            cx.update(|cx| match connected {
                Ok(transport) => Self::connect(Arc::new(transport), address, Some(token), cx),
                Err(e) => cx.update_global::<Self, _>(|session, _| {
                    session.connection.pairing = Pairing::Failed(e.explain(&address));
                }),
            });
        })
        .detach();
    }

    /// Loads the projects, the chats and the open chat's messages anew.
    pub fn reload(cx: &mut App) {
        Self::call::<ListProjects>(NoParams {}, cx, |session, projects| {
            session.projects.list = projects;
            session.projects.loaded = true;
        });
        Self::reload_chats(cx);
        if let Some(open) = Self::get(cx).chats.open.clone() {
            Self::load_messages(open, cx);
        }
    }

    /// Opens `transport`'s socket again whenever it closes, while it is the session's transport.
    /// A refused token ends the session: the device has to pair again.
    fn watch(transport: Arc<dyn Transport>, cx: &mut App) {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(RECONNECT_EVERY).await;
                let current = cx.update(|cx| {
                    Self::get(cx)
                        .connection
                        .transport
                        .as_ref()
                        .is_some_and(|t| Arc::ptr_eq(t, &transport))
                });
                if !current {
                    return;
                }
                if !transport.is_closed() {
                    continue;
                }
                let saved = cx.update(|cx| {
                    let connection = &Self::get(cx).connection;
                    connection
                        .saved()
                        .map(|(address, token)| (address.to_string(), token.to_string()))
                });
                let Some((address, token)) = saved else {
                    return;
                };
                cx.update(|cx| {
                    cx.update_global::<Self, _>(|session, _| {
                        session.connection.error = Some("Reconnecting".into());
                    });
                });
                loop {
                    let task = cx.background_spawn({
                        let address = address.clone();
                        let token = token.clone();
                        async move { RemoteTransport::connect(&address, &token) }
                    });
                    match task.await {
                        Ok(again) => {
                            cx.update(|cx| {
                                Self::connect(Arc::new(again), address, Some(token), cx);
                            });
                            return;
                        }
                        Err(e @ ClientError::Unauthorized(_)) => {
                            cx.update(|cx| {
                                cx.update_global::<Self, _>(|session, _| {
                                    session.connection.transport = None;
                                    session.connection.token = None;
                                    session.connection.pairing =
                                        Pairing::Failed(e.explain(&address));
                                });
                            });
                            return;
                        }
                        Err(e) => {
                            log::info!(error:% = e; "reconnecting failed: {{error}}");
                            cx.background_executor().timer(RECONNECT_EVERY).await;
                        }
                    }
                }
            }
        })
        .detach();
    }

    /// Loads the chat list anew.
    pub fn reload_chats(cx: &mut App) {
        Self::call::<ListChats>(NoParams {}, cx, |session, chats| session.chats.list = chats);
    }

    /// Opens chat `chat_id` and loads its messages. Messages kept from an earlier visit, or
    /// fetched ahead, show at once while the Patchwork's answer brings them up to date.
    pub fn open(chat_id: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            let was = session.chats.open.replace(chat_id.clone());
            session.messages.switch(was.as_deref(), Some(&chat_id));
        });
        Self::load_messages(chat_id, cx);
    }

    /// Fetches chat `chat_id`'s messages ahead of its opening, unless they are kept already, so
    /// it opens at once.
    pub fn prefetch(chat_id: String, cx: &mut App) {
        let session = Self::get(cx);
        if session.chats.is_open(&chat_id) || session.messages.has_kept(&chat_id) {
            return;
        }
        Self::load_messages(chat_id, cx);
    }

    /// Makes a chat in project `project_id`, or in none, on the Patchwork's defaults, and opens
    /// it once made.
    pub fn create_chat(project_id: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            let was = session.chats.open.take();
            session.messages.switch(was.as_deref(), None);
        });
        let params = NewChatParams {
            project_id,
            ..NewChatParams::default()
        };
        Self::call::<CreateChat>(params, cx, |session, chat| {
            session.chats.open = Some(chat.id.clone());
            session.chats.upsert(chat);
        });
    }

    /// Moves chat `chat_id` to the archive on the Patchwork. The list drops it at once; a failure
    /// loads the chats again, which brings it back.
    pub fn archive_chat(chat_id: String, cx: &mut App) {
        // Archived chats are not listed, so the list drops it; the Patchwork's push brings it back
        // marked archived.
        cx.update_global::<Self, _>(|session, _| {
            session.messages.forget(&chat_id);
            if session.chats.remove(&chat_id) {
                session.messages.clear();
            }
        });
        let params = ArchiveParams {
            chat_id,
            archived: true,
        };
        Self::change::<ArchiveChat>(params, cx);
    }

    /// Deletes chat `chat_id` for good on the Patchwork. The list drops it at once; a failure
    /// loads the chats again, which brings it back.
    pub fn delete_chat(chat_id: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.approvals.forget_chat(&chat_id);
            session.messages.forget(&chat_id);
            if session.chats.remove(&chat_id) {
                session.messages.clear();
            }
        });
        Self::change::<DeleteChat>(ChatParams { chat_id }, cx);
    }

    /// Removes project `project_id` and its chats from the Patchwork; the folder stays on the
    /// computer. The list drops it at once; a failure loads the list again, which brings it back.
    pub fn remove_project(project_id: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.projects.list.retain(|p| p.id != project_id);
            session
                .chats
                .list
                .retain(|c| c.project_id.as_deref() != Some(project_id.as_str()));
        });
        Self::change::<RemoveProject>(ProjectParams { project_id }, cx);
    }

    /// Loads chat `chat_id`'s messages: the open chat shows them, and another keeps them for
    /// when it opens.
    fn load_messages(chat_id: String, cx: &mut App) {
        let params = ChatParams {
            chat_id: chat_id.clone(),
        };
        Self::call::<ListMessages>(params, cx, move |session, messages| {
            for message in &messages {
                session.approvals.note(message);
            }
            if session.chats.is_open(&chat_id) {
                session.messages.list = messages;
            } else {
                session.messages.keep(&chat_id, messages);
            }
        });
    }

    /// Closes the open chat, keeping its messages for when it opens again.
    pub fn close(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            let was = session.chats.open.take();
            session.messages.switch(was.as_deref(), None);
        });
    }

    /// Sends `text` to the open chat, with `files`, each a name and what it holds. While a turn
    /// runs it steers that turn, or with `queue` waits for it to end.
    pub fn send(text: String, files: Vec<(String, Vec<u8>)>, queue: bool, cx: &mut App) {
        use base64::Engine as _;
        let Some(chat_id) = Self::get(cx).chats.open.clone() else {
            return;
        };
        let uploads = files
            .into_iter()
            .map(|(name, bytes)| Upload {
                name,
                data: base64::prelude::BASE64_STANDARD.encode(bytes),
            })
            .collect();
        let params = SendParams {
            chat_id,
            text,
            uploads,
            queue,
        };
        Self::call::<SendTurn>(params, cx, |_, _| {});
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

    /// Allows or denies a waiting approval.
    pub fn answer(approval: &PendingApproval, allow: bool, cx: &mut App) {
        let params = AnswerParams {
            chat_id: approval.chat_id.clone(),
            approval_id: approval.id.clone(),
            allow: Some(allow),
            answers: None,
        };
        let id = approval.id.clone();
        Self::call::<AnswerApproval>(params, cx, move |session, ()| {
            session.approvals.remove(&id);
        });
    }

    /// Loads the devices paired with the Patchwork.
    pub fn load_devices(cx: &mut App) {
        Self::call_then::<ListDevices>(NoParams {}, cx, |session, answer| match answer {
            Ok(list) => {
                session.devices.list = list;
                session.devices.loaded = true;
                session.devices.error = None;
            }
            Err(e) => session.devices.error = Some(e.to_string()),
        });
    }

    /// Loads the Patchwork's version and platform.
    pub fn load_server_info(cx: &mut App) {
        Self::call::<GetServerInfo>(NoParams {}, cx, |session, info| session.server = Some(info));
    }

    /// Unpairs the device with `id`, which is cut off at once and has to pair again.
    pub fn unpair_device(id: String, cx: &mut App) {
        let params = DeviceParams { id: id.clone() };
        Self::call_then::<RevokeDevice>(params, cx, move |session, answer| match answer {
            Ok(()) => {
                session.devices.remove(&id);
                session.devices.error = None;
            }
            Err(e) => session.devices.error = Some(e.to_string()),
        });
    }

    /// Unpairs this device: forgets the Patchwork at once, and asks it, off the UI thread, to
    /// forget this device's token too. The session starts over, unpaired.
    pub fn unpair(cx: &mut App) {
        let connection = &Self::get(cx).connection;
        let transport = connection.transport.clone();
        let token = connection.token.clone();
        cx.update_global::<Self, _>(|session, _| *session = Self::default());
        let (Some(transport), Some(token)) = (transport, token) else {
            return;
        };
        cx.background_spawn(async move {
            let this = ConnectionState {
                token: Some(token),
                ..ConnectionState::default()
            };
            let revoked = transport
                .call::<ListDevices>(&NoParams {})
                .and_then(|list| {
                    let Some(device) = list.into_iter().find(|d| this.is_this_device(d)) else {
                        return Ok(());
                    };
                    transport.call::<RevokeDevice>(&DeviceParams { id: device.id })
                });
            match revoked {
                Ok(()) => log::info!("unpaired this device"),
                // The Patchwork shuts this device's socket as it revokes it, which can cut off
                // the answer; either way this device has forgotten the token.
                Err(e) => log::info!(error:% = e; "unpairing on the Patchwork: {{error}}"),
            }
        })
        .detach();
    }

    /// Calls `M` off the UI thread and hands its answer to `done`, or keeps its error.
    fn call<M: Method>(
        params: M::Params,
        cx: &mut App,
        done: impl FnOnce(&mut Self, M::Output) + 'static,
    ) where
        M::Params: Send + 'static,
        M::Output: Send + 'static,
    {
        Self::call_then::<M>(params, cx, |session, answer| match answer {
            Ok(output) => done(session, output),
            Err(e) => session.connection.error = Some(e.to_string()),
        });
    }

    /// Calls `M`, a change the lists already show, off the UI thread. A failure keeps its error
    /// and loads everything again, so the lists show what the Patchwork still has.
    fn change<M: Method<Output = ()>>(params: M::Params, cx: &mut App)
    where
        M::Params: Send + 'static,
    {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<M>(&params) });
        cx.spawn(async move |cx| {
            let Err(e) = task.await else {
                return;
            };
            cx.update(|cx| {
                if Self::get(cx).connection.is_through(&source) {
                    cx.update_global::<Self, _>(|session, _| {
                        session.connection.error = Some(e.to_string());
                    });
                    Self::reload(cx);
                }
            });
        })
        .detach();
    }

    /// Calls `M` off the UI thread and hands its answer or its error to `done`, while the
    /// session still calls through the same transport.
    fn call_then<M: Method>(
        params: M::Params,
        cx: &mut App,
        done: impl FnOnce(&mut Self, Result<M::Output, ClientError>) + 'static,
    ) where
        M::Params: Send + 'static,
        M::Output: Send + 'static,
    {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<M>(&params) });
        cx.spawn(async move |cx| {
            let answer: Result<M::Output, ClientError> = task.await;
            cx.update(|cx| {
                if Self::get(cx).connection.is_through(&source) {
                    cx.update_global::<Self, _>(|session, _| done(session, answer));
                }
            });
        })
        .detach();
    }

    /// Takes in one push, handing each part to its store.
    fn apply(&mut self, push: Push) {
        match push {
            Push::ChatUpserted(chat) => self.chats.upsert(chat),
            Push::ChatDeleted(gone) => {
                self.approvals.forget_chat(&gone.id);
                self.messages.forget(&gone.id);
                if self.chats.remove(&gone.id) {
                    self.messages.clear();
                }
            }
            Push::MessageUpserted(message) => {
                self.approvals.note(&message);
                if self.chats.is_open(&message.chat_id) {
                    self.messages.upsert(message);
                } else {
                    self.messages.upsert_kept(message);
                }
            }
            Push::MessageDeleted(gone) => {
                self.messages.remove(&gone.id);
                self.approvals.forget_message(&gone.id);
            }
        }
    }
}
