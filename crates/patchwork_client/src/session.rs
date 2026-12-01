//! The client store: a Patchwork's projects and chats, the open chat's messages, the approvals
//! waiting, the paired devices, and how the connection stands, kept current from a [`Transport`].

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{App, AppContext as _, BorrowAppContext as _, Global};
use patchwork_protocol::{Capabilities, CapabilityVersion, Compatibility, Features, Method, NoParams};
use patchwork_protocol::app::ServerInfo;
use patchwork_protocol::app::ProjectParams;
use patchwork_protocol::chats::{ArchiveParams, Chat, ChatParams, NewChatParams, UpdateChatParams};
use patchwork_protocol::devices::{DeviceAbout, DeviceParams};
use patchwork_protocol::methods::{
    AnswerApproval, ArchiveChat, CreateChat, DeleteChat, DescribeDevice, GetServerInfo, GetUsage,
    ListChats, ListDevices, ListMessages, ListProjects, RemoveProject, RevokeDevice, SendTurn,
    SteerTurn, StopTurn, UnqueueTurn, UpdateChat,
};
use patchwork_protocol::pushes::Push;
use patchwork_protocol::turns::{AnswerParams, QueuedParams, SendParams, Upload};
use patchwork_protocol::usage::UsageParams;

use crate::stores::{
    ApprovalsStore, ChatsStore, ConnectionState, DevicesStore, Draft, MessagesStore, Pairing,
    PendingApproval, RemoteProjectsStore, UsageStore,
};
use crate::transport::{ClientError, RemoteTransport, Transport};

/// How often the session looks whether its socket closed, and waits between tries to open it
/// again.
const RECONNECT_EVERY: Duration = Duration::from_secs(3);

/// What the pairing screen says once the Patchwork unpaired this device from its side.
const UNPAIRED_THERE: &str =
    "This phone was unpaired on the computer. To use it again, pair with a new code";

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
    /// Subscription usage limits per connected agent, once Usage loads them.
    pub usage: UsageStore,
    /// The Patchwork's version and platform, loaded on each connect.
    pub server: Option<ServerInfo>,
    /// What this device is: its model, system and app version, which it tells the Patchwork
    /// on pairing and on each connect so its list of devices shows more than a name.
    pub about: DeviceAbout,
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

    /// Sets what this device says about itself on pairing and on each connect.
    pub fn set_about(about: DeviceAbout, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| session.about = about);
    }

    /// Whether this build and the connected Patchwork speak a common capability version, once
    /// [`Self::server`] has loaded.
    #[must_use]
    pub fn compatibility(&self) -> Option<Compatibility> {
        self.server
            .as_ref()
            .map(|server| Capabilities::current().check(server.capabilities))
    }

    /// Whether the connected Patchwork advertises at least `capability`.
    #[must_use]
    pub fn server_supports(&self, capability: CapabilityVersion) -> bool {
        self.server
            .as_ref()
            .is_some_and(|server| server.supports(capability))
    }

    /// Whether the connected Patchwork advertises every bit in `feature`.
    #[must_use]
    pub fn server_has_feature(&self, feature: Features) -> bool {
        self.server
            .as_ref()
            .is_some_and(|server| server.has_feature(feature))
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
        Self::describe(cx);
        Self::reload(cx);
    }

    /// Tells the Patchwork what this paired device is, so its list of devices stays current as
    /// the app updates. An older Patchwork refuses the call, which changes nothing here.
    fn describe(cx: &mut App) {
        let session = Self::get(cx);
        if session.connection.token.is_none() || session.about.is_empty() {
            return;
        }
        let about = session.about.clone();
        Self::call_then::<DescribeDevice>(about, cx, |_, answer| {
            if let Err(e) = answer {
                log::info!(error:% = e; "the Patchwork did not take this device's details: {{error}}");
            }
        });
    }

    /// Claims pairing `code` at `address` as the device `name`, then connects with the token it
    /// gets. [`ConnectionState::saved`] has the token after, for the app to keep.
    pub fn pair(address: String, code: String, name: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.connection.pairing = Pairing::Connecting;
        });
        let about = Self::get(cx).about.clone();
        let task = cx.background_spawn({
            let address = address.clone();
            async move {
                let claimed =
                    RemoteTransport::pair(&address, &code, &name, std::env::consts::OS, &about)?;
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
                Err(ClientError::Unauthorized(_)) => Self::unpaired_there(cx),
                Err(e) => cx.update_global::<Self, _>(|session, _| {
                    session.connection.pairing = Pairing::Failed(e.explain(&address));
                }),
            });
        })
        .detach();
    }

    /// Loads `server.info` first to verify capability compatibility, and when compatible loads the
    /// projects, chats, and open chat's messages. Checking `server.info` first avoids firing
    /// parallel RPCs that would fail with noisy errors when a breaking capability bump occurs.
    pub fn reload(cx: &mut App) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        let source = Arc::downgrade(&transport);
        let task =
            cx.background_spawn(async move { transport.call::<GetServerInfo>(&NoParams {}) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                match answer {
                    Ok(info) => {
                        let compatible = Capabilities::current()
                            .check(info.capabilities)
                            .is_compatible();
                        cx.update_global::<Self, _>(|session, _| {
                            session.server = Some(info);
                            session.connection.error = None;
                        });
                        if compatible {
                            Self::reload_lists(cx);
                        }
                    }
                    Err(e) => {
                        cx.update_global::<Self, _>(|session, _| {
                            session.connection.error = Some(e.to_string());
                        });
                    }
                }
            });
        })
        .detach();
    }

    /// Loads the projects, chats, and open chat's messages once compatibility has been verified.
    fn reload_lists(cx: &mut App) {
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
                        Err(ClientError::Unauthorized(_)) => {
                            cx.update(Self::unpaired_there);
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
            session.chats.draft = None;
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
            session.chats.draft = None;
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

    /// Moves chat `chat_id` to the archive on the Patchwork, closing it when it is open. The list
    /// marks it archived at once; a failure loads the chats again, which brings it back.
    pub fn archive_chat(chat_id: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.messages.forget(&chat_id);
            if session.chats.close(&chat_id) {
                session.messages.clear();
            }
            session
                .chats
                .update(&chat_id, |c| c.archived_at = Some(now_ms()));
        });
        let params = ArchiveParams {
            chat_id,
            archived: true,
        };
        Self::change::<ArchiveChat>(params, cx);
    }

    /// Brings chat `chat_id` back from the archive, as an undo of [`Self::archive_chat`] does.
    pub fn unarchive_chat(chat_id: String, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.update(&chat_id, |c| c.archived_at = None);
        });
        let params = ArchiveParams {
            chat_id,
            archived: false,
        };
        Self::change::<ArchiveChat>(params, cx);
    }

    /// Renames chat `chat_id` to `title`, trimmed. An empty title changes nothing.
    pub fn rename_chat(chat_id: String, title: &str, cx: &mut App) {
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        cx.update_global::<Self, _>(|session, _| {
            session
                .chats
                .update(&chat_id, |c| c.title.clone_from(&title));
        });
        let params = UpdateChatParams {
            chat_id,
            title: Some(title),
            pinned: None,
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Pins chat `chat_id` to the top of the lists, or unpins it. Only a chat in a project can
    /// be pinned; the Patchwork refuses the rest, and the list then shows it unpinned again.
    pub fn pin_chat(chat_id: String, pinned: bool, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.update(&chat_id, |c| c.pinned = pinned);
        });
        let params = UpdateChatParams {
            chat_id,
            title: None,
            pinned: Some(pinned),
        };
        Self::change::<UpdateChat>(params, cx);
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
            session.chats.draft = None;
            let was = session.chats.open.take();
            session.messages.switch(was.as_deref(), None);
        });
    }

    /// Begins a chat in project `project_id`, or in none, closing the open chat.
    ///
    /// The Patchwork makes the chat when its first message is sent, so a new chat left empty
    /// leaves nothing in the list.
    pub fn start_draft(project_id: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            let was = session.chats.open.take();
            session.messages.switch(was.as_deref(), None);
            session.chats.draft = Some(Draft { project_id });
        });
    }

    /// Sends `text` to the open chat, with `files`, each a name and what it holds. While a turn
    /// runs it steers that turn, or with `queue` waits for it to end.
    pub fn send(text: String, files: Vec<(String, Vec<u8>)>, queue: bool, cx: &mut App) {
        use base64::Engine as _;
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
                Self::send_draft(draft, text, uploads, cx);
            }
            return;
        };
        let params = SendParams {
            chat_id,
            text,
            uploads,
            queue,
        };
        Self::call::<SendTurn>(params, cx, |_, _| {});
    }

    /// Makes the chat `draft` began and sends `text` with `uploads` as its first message.
    ///
    /// The made chat opens unless another was opened meanwhile. When the Patchwork can't make
    /// it, the draft stays, so the next send tries again.
    fn send_draft(draft: Draft, text: String, uploads: Vec<Upload>, cx: &mut App) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        // Taken now, so a second send while the first is on its way makes no second chat.
        cx.update_global::<Self, _>(|session, _| session.chats.draft = None);
        let params = NewChatParams {
            project_id: draft.project_id.clone(),
            ..NewChatParams::default()
        };
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<CreateChat>(&params) });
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
                        Self::call::<SendTurn>(params, cx, |_, _| {});
                    }
                    Err(e) => cx.update_global::<Self, _>(|session, _| {
                        session.connection.error = Some(e.to_string());
                        if session.chats.open.is_none() {
                            session.chats.draft.get_or_insert(draft);
                        }
                    }),
                }
            });
        })
        .detach();
    }

    /// Lists `chat`, just made from a draft, and opens it unless another chat was opened since.
    fn made_from_draft(&mut self, chat: Chat) {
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

    /// Loads subscription usage limits from the Patchwork. When `agent` is `Some`, refreshes only
    /// that agent and briefly shows "Up to date" if `refresh` returned unchanged percentages.
    pub fn load_usage(refresh: bool, agent: Option<String>, cx: &mut App) {
        const UP_TO_DATE_FOR: Duration = Duration::from_millis(1200);

        let session = Self::get(cx);
        let Some(transport) = session.connection.transport.clone() else {
            return;
        };
        if let Some(id) = agent.as_deref() {
            if session.usage.pending.contains(id) {
                return;
            }
        } else if session.usage.loading {
            return;
        }

        let agent_for_state = agent.clone();
        cx.update_global::<Self, _>(|session, _| {
            if let Some(id) = agent_for_state {
                if session.usage.up_to_date.as_deref() == Some(id.as_str()) {
                    session.usage.up_to_date = None;
                }
                session.usage.pending.insert(id);
            } else {
                session.usage.loading = true;
                session.usage.error = None;
            }
        });

        let source = Arc::downgrade(&transport);
        let params = UsageParams {
            refresh,
            agent: agent.clone(),
        };
        let task = cx.background_spawn(async move { transport.call::<GetUsage>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            let clear_up_to_date = cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return None;
                }
                let mut flash = None;
                cx.update_global::<Self, _>(|session, _| match answer {
                    Ok(snapshot) => {
                        let unchanged =
                            session
                                .usage
                                .apply(snapshot, agent.as_deref(), refresh, now_ms());
                        if unchanged && let Some(id) = agent {
                            session.usage.up_to_date = Some(id.clone());
                            flash = Some(id);
                        }
                    }
                    Err(e) => {
                        if let Some(id) = agent {
                            session.usage.pending.remove(&id);
                        } else {
                            session.usage.loading = false;
                        }
                        session.usage.error = Some(e.to_string());
                    }
                });
                flash
            });
            if let Some(id) = clear_up_to_date {
                cx.background_executor().timer(UP_TO_DATE_FOR).await;
                cx.update(|cx| {
                    if Self::get(cx).connection.is_through(&source) {
                        cx.update_global::<Self, _>(|session, _| {
                            if session.usage.up_to_date.as_deref() == Some(id.as_str()) {
                                session.usage.up_to_date = None;
                            }
                        });
                    }
                });
            }
        })
        .detach();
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

    /// Starts the session over, unpaired, keeping what this device says about itself.
    fn start_over(&mut self) {
        *self = Self {
            about: std::mem::take(&mut self.about),
            ..Self::default()
        };
    }

    /// Starts the session over, unpaired, because the Patchwork refused this device's token: it
    /// was unpaired there, so this device forgets the Patchwork too and says why.
    fn unpaired_there(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.start_over();
            session.connection.error = Some(UNPAIRED_THERE.into());
        });
    }

    /// Unpairs this device: forgets the Patchwork at once, and asks it, off the UI thread, to
    /// forget this device's token too. The session starts over, unpaired.
    pub fn unpair(cx: &mut App) {
        let connection = &Self::get(cx).connection;
        let transport = connection.transport.clone();
        let token = connection.token.clone();
        cx.update_global::<Self, _>(|session, _| session.start_over());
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

/// The time now, in milliseconds since the Unix epoch, as the Patchwork stamps its chats.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::chats::{AccessMode, Chat, ChatStatus};

    use patchwork_protocol::devices::DeviceAbout;

    use super::Session;
    use crate::Pairing;

    fn chat(id: &str, status: ChatStatus) -> Chat {
        Chat {
            id: id.to_string(),
            project_id: None,
            title: String::new(),
            agent: "claude".to_string(),
            model: None,
            access_mode: AccessMode::default(),
            session_id: None,
            effort: None,
            status,
            position: 0,
            created_at: 0,
            updated_at: 0,
            archived_at: None,
            pinned: false,
            worktree_path: None,
            branch: None,
            checkpoint_ref: None,
        }
    }

    #[test]
    fn starting_over_forgets_the_patchwork_but_not_what_this_device_is() {
        let mut session = Session {
            about: DeviceAbout {
                model: Some("Galaxy S24".into()),
                ..DeviceAbout::default()
            },
            ..Session::default()
        };
        session.connection.pairing = Pairing::Connected("http://pc:7703".into());
        session.connection.token = Some("token".into());
        session.chats.open = Some("a".into());
        session.start_over();
        assert_eq!(session.connection.pairing, Pairing::Unpaired);
        assert!(session.connection.token.is_none());
        assert!(session.chats.open.is_none());
        assert_eq!(session.about.model.as_deref(), Some("Galaxy S24"));
    }

    #[test]
    fn a_chat_made_from_a_draft_opens_in_its_place() {
        let mut session = Session::default();
        session.made_from_draft(chat("a", ChatStatus::Idle));
        assert_eq!(session.chats.open.as_deref(), Some("a"));
        assert_eq!(session.chats.list.len(), 1);
    }

    #[test]
    fn a_chat_made_from_a_draft_leaves_a_chat_opened_since_open() {
        let mut session = Session::default();
        session.chats.open = Some("b".to_string());
        session.made_from_draft(chat("a", ChatStatus::Idle));
        assert_eq!(session.chats.open.as_deref(), Some("b"));
        assert!(
            session.chats.find("a").is_some(),
            "the made chat is still listed"
        );
    }
}
