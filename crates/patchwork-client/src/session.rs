//! The client store: a Patchwork's projects and chats, the open chat's messages, the approvals
//! waiting, the paired devices, and how the connection stands, kept current from a [`Transport`].

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::{mpsc, oneshot};
use futures::{FutureExt as _, StreamExt as _};
use gpui::{App, AppContext as _, BorrowAppContext as _, Global};
use patchwork_protocol::{Capabilities, Compatibility, Features, Method, NoParams};
use patchwork_protocol::app::{AgentParams, DesktopUpdate, ServerInfo};
use patchwork_protocol::app::ProjectParams;
use patchwork_protocol::chats::{ArchiveParams, Chat, ChatParams, NewChatParams, UpdateChatParams};
use patchwork_protocol::devices::{DeviceAbout, DeviceParams};
use patchwork_protocol::methods::{
    AnswerApproval, ArchiveChat, CreateChat, DeleteChat, DescribeDevice, GetServerInfo,
    GetSettings, GetUpdate, GetUsage, InstallUpdate, ListAgents, ListChats, ListDevices,
    ListModels, ListMessages, ListProjects, RemoveProject, RevokeDevice, SendTurn, SteerTurn,
    StopTurn, UnqueueTurn, UpdateChat,
};
use patchwork_protocol::pushes::{Appended, Push};
use patchwork_protocol::turns::{AnswerParams, QueuedParams, SendParams, Upload};
use patchwork_protocol::usage::UsageParams;

use crate::stores::{
    AgentsStore, ApprovalsStore, ChatsStore, ConnectionState, DevicesStore, Draft, MessagesStore,
    Pairing, PendingApproval, RemoteProjectsStore, UsageStore,
};
use crate::transport::{Arrival, ClientError, Ended, RemoteTransport, Transport};

/// How long the session waits before its second try to open a lost socket again. The first try
/// is made at once, and each wait after is twice the one before.
const DESKTOP_UPDATE_POLL: Duration = Duration::from_secs(1);
const RECONNECT_FIRST: Duration = Duration::from_millis(250);
/// The longest it waits between tries.
const RECONNECT_MOST: Duration = Duration::from_secs(5);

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
    /// The agents new chats can start on, and their models as pickers load them.
    pub agents: AgentsStore,
    /// The Patchwork's version and platform, loaded on each connect.
    pub server: Option<ServerInfo>,
    /// Where updating Patchwork on the computer stands, once loaded.
    pub desktop_update: Option<DesktopUpdate>,
    /// Why the last ask to update the computer failed.
    pub desktop_update_error: Option<String>,
    polling_desktop_update: bool,
    /// What this device is: its model, system and app version, which it tells the Patchwork
    /// on pairing and on each connect so its list of devices shows more than a name.
    pub about: DeviceAbout,
    /// What keeps a loaded list and the pushes around it in the order the Patchwork sent them.
    order: Order,
}

impl Global for Session {}

/// What a loaded list holds, which is what pushes it has to be put in order with.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Loaded {
    /// The chats.
    Chats,
    /// One chat's messages.
    Messages(String),
}

impl Loaded {
    /// Whether `push` changes what this list holds.
    fn takes(&self, push: &Push) -> bool {
        match (self, push) {
            (Self::Chats, Push::ChatUpserted(_) | Push::ChatDeleted(_)) => true,
            (Self::Messages(chat), Push::MessageUpserted(message)) => *chat == message.chat_id,
            (Self::Messages(chat), Push::MessageAppended(appended)) => *chat == appended.chat_id,
            (Self::Messages(chat), Push::MessageDeleted(gone)) => *chat == gone.chat_id,
            _ => false,
        }
    }
}

/// The order of what the connection sent, kept where it matters.
///
/// A list's answer and the pushes around it come over one socket in the order the Patchwork
/// sent them, but reach the stores apart: a push sent after the answer can be taken before it,
/// and the answer would then put back what the push changed. So a list remembers when it came,
/// a push older than its list is skipped, and the pushes taken while a list loads are taken
/// again after it.
#[derive(Debug, Default)]
struct Order {
    /// How many lists are loading.
    loading: usize,
    /// The pushes taken while one is, each with when it came.
    since: Vec<(u64, Push)>,
    /// When the chats last loaded came.
    chats_at: u64,
    /// When each chat's messages last loaded came.
    messages_at: HashMap<String, u64>,
    /// The chats whose messages are loading.
    messages_loading: HashSet<String>,
}

impl Order {
    /// Whether `push`, which came at `at`, is older than the list it changes, so the list
    /// already has what it says.
    fn is_behind(&self, at: u64, push: &Push) -> bool {
        match push {
            Push::ChatUpserted(_) => at < self.chats_at,
            Push::MessageUpserted(message) => self.is_behind_messages(at, &message.chat_id),
            Push::MessageAppended(appended) => self.is_behind_messages(at, &appended.chat_id),
            // Something gone stays gone, whichever came first.
            Push::ChatDeleted(_) | Push::MessageDeleted(_) => false,
        }
    }

    fn is_behind_messages(&self, at: u64, chat_id: &str) -> bool {
        self.messages_at
            .get(chat_id)
            .is_some_and(|loaded| at < *loaded)
    }
}

/// What a round of pushes showed to be behind, to load again.
#[derive(Debug, Default, PartialEq, Eq)]
struct Behind {
    /// Pushes were missed, so every list is.
    everything: bool,
    /// The chats whose messages are.
    chats: Vec<String>,
}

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

    /// Takes answers and pushes from `transport`, reached at `address`, and loads its projects,
    /// its chats and the open chat's messages. With the device's `token`, it connects again
    /// whenever the socket closes.
    pub fn connect(
        transport: Arc<dyn Transport>,
        address: String,
        token: Option<String>,
        cx: &mut App,
    ) {
        let (arrivals, mut received) = mpsc::unbounded::<Arrival>();
        transport.subscribe(Box::new(move |arrival| {
            let _ = arrivals.unbounded_send(arrival);
        }));
        // Weak, so the transport and its socket go once the session lets go of them.
        let source = Arc::downgrade(&transport);
        cx.spawn(async move |cx| {
            while let Some(first) = received.next().await {
                // Everything that has come is taken in one go, so a burst draws once.
                let mut round = vec![first];
                while let Some(Some(next)) = received.next().now_or_never() {
                    round.push(next);
                }
                cx.update(|cx| {
                    // A transport the session let go of, as when the phone unpaired, changes
                    // nothing any more.
                    if !Self::get(cx).connection.is_through(&source) {
                        return;
                    }
                    let behind = cx.update_global::<Self, _>(|session, _| session.take(round));
                    if behind.everything {
                        Self::reload_lists(cx);
                    }
                    for chat_id in behind.chats {
                        Self::load_messages(chat_id, cx);
                    }
                });
            }
        })
        .detach();
        if token.is_some() {
            Self::watch(&transport, cx);
        }
        cx.update_global::<Self, _>(|session, _| {
            // What was kept came over another connection, and may have changed since.
            session.order = Order::default();
            session.messages.forget_kept();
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
                log::info!("the Patchwork did not take this device's details: {e}");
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
        cx.spawn(async move |cx| {
            // The computer may be off or away for now, so this keeps trying for as long as the
            // screen shows its own state, and stops once the person pairs by hand.
            let mut shown = Pairing::Connecting;
            let mut wait = RECONNECT_FIRST;
            loop {
                let task = cx.background_spawn({
                    let address = address.clone();
                    let token = token.clone();
                    async move { RemoteTransport::connect(&address, &token) }
                });
                let connected = task.await;
                if cx.update(|cx| Self::get(cx).connection.pairing != shown) {
                    return;
                }
                match connected {
                    Ok(transport) => {
                        cx.update(|cx| {
                            Self::connect(Arc::new(transport), address, Some(token), cx);
                        });
                        return;
                    }
                    Err(ClientError::Unauthorized(_)) => {
                        cx.update(Self::unpaired_there);
                        return;
                    }
                    Err(e) => {
                        shown = Pairing::Failed(e.explain(&address));
                        cx.update(|cx| {
                            cx.update_global::<Self, _>(|session, _| {
                                session.connection.pairing = shown.clone();
                            });
                        });
                        cx.background_executor().timer(wait).await;
                        wait = (wait * 2).min(RECONNECT_MOST);
                        if cx.update(|cx| Self::get(cx).connection.pairing != shown) {
                            return;
                        }
                    }
                }
            }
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
        Self::load_agents(cx);
        Self::load_desktop_update(cx);
    }

    /// Loads where updating Patchwork on the computer stands, and asks again while it checks or
    /// downloads. A Patchwork that can't update from here leaves it empty.
    pub fn load_desktop_update(cx: &mut App) {
        let unsupported = Self::get(cx)
            .server
            .as_ref()
            .is_some_and(|s| !s.has_feature(Features::UPDATES));
        if !unsupported {
            Self::ask_desktop_update::<GetUpdate>(cx);
        }
    }

    /// Asks the computer to download the newest Patchwork and restart into it.
    pub fn install_desktop_update(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| session.desktop_update_error = None);
        Self::ask_desktop_update::<InstallUpdate>(cx);
    }

    fn ask_desktop_update<M: Method<Params = NoParams, Output = DesktopUpdate>>(cx: &mut App) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<M>(&NoParams {}) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            let poll = cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return false;
                }
                cx.update_global::<Self, _>(|session, _| {
                    match answer {
                        Ok(update) => {
                            session.desktop_update_error = None;
                            session.desktop_update = Some(update);
                        }
                        Err(e) if M::NAME == InstallUpdate::NAME => {
                            session.desktop_update_error = Some(e.to_string());
                        }
                        Err(_) => session.desktop_update = None,
                    }
                    let poll = !session.polling_desktop_update
                        && session
                            .desktop_update
                            .as_ref()
                            .is_some_and(DesktopUpdate::is_busy);
                    session.polling_desktop_update |= poll;
                    poll
                })
            });
            if poll {
                cx.background_executor().timer(DESKTOP_UPDATE_POLL).await;
                cx.update(|cx| {
                    cx.update_global::<Self, _>(|session, _| {
                        session.polling_desktop_update = false;
                    });
                    if Self::get(cx).connection.is_through(&source) {
                        Self::load_desktop_update(cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Loads the agents and the default one. A Patchwork without them leaves the pickers empty.
    pub fn load_agents(cx: &mut App) {
        Self::call_then::<ListAgents>(NoParams {}, cx, |session, answer| {
            if let Ok(list) = answer {
                session.agents.list = list;
            }
        });
        Self::call_then::<GetSettings>(NoParams {}, cx, |session, answer| {
            if let Ok(settings) = answer {
                session.agents.default_agent = Some(settings.default_agent);
            }
        });
    }

    /// Loads the models agent `agent` offers, unless they are loaded or on their way.
    pub fn load_models(agent: String, cx: &mut App) {
        let agents = &Self::get(cx).agents;
        if agents.models.contains_key(&agent) || agents.loading.contains(&agent) {
            return;
        }
        cx.update_global::<Self, _>(|session, _| {
            session.agents.loading.insert(agent.clone());
        });
        let params = AgentParams {
            agent: agent.clone(),
        };
        Self::call_then::<ListModels>(params, cx, move |session, answer| {
            session.agents.loading.remove(&agent);
            match answer {
                Ok(models) => {
                    session.agents.unlisted.remove(&agent);
                    session.agents.models.insert(agent, models);
                }
                Err(_) => {
                    session.agents.unlisted.insert(agent);
                }
            }
        });
    }

    /// Picks the agent and model the chat being drafted is made on.
    pub fn pick_draft_model(agent: String, model: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            if let Some(draft) = session.chats.draft.as_mut() {
                draft.agent = Some(agent);
                draft.model = model;
            }
        });
    }

    /// Moves chat `chat_id` to `agent` and `model`. The list shows it at once; the agent only
    /// changes before the chat's first turn, and a refusal loads the chats again.
    pub fn set_chat_model(chat_id: String, agent: String, model: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.update(&chat_id, |c| {
                c.agent.clone_from(&agent);
                c.model.clone_from(&model);
            });
        });
        let params = UpdateChatParams {
            chat_id,
            agent: Some(agent),
            model,
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Opens `transport`'s socket again once it closes, while it is the session's transport.
    /// A refused token ends the session: the device has to pair again.
    fn watch(transport: &Arc<dyn Transport>, cx: &mut App) {
        let (ended, closed) = oneshot::channel();
        transport.on_close(Box::new(move |how| {
            let _ = ended.send(how);
        }));
        let source = Arc::downgrade(transport);
        let opened = Instant::now();
        cx.spawn(async move |cx| {
            let Ok(how) = closed.await else {
                return;
            };
            let lasted = opened.elapsed();
            let saved = |cx: &mut App| {
                let connection = &Self::get(cx).connection;
                connection
                    .is_through(&source)
                    .then(|| connection.saved())
                    .flatten()
                    .map(|(address, token)| (address.to_string(), token.to_string()))
            };
            let Some((address, token)) = cx.update(saved) else {
                return;
            };
            if how == Ended::Unauthorized {
                cx.update(Self::unpaired_there);
                return;
            }
            cx.update(|cx| {
                cx.update_global::<Self, _>(|session, _| {
                    session.connection.error = Some("Reconnecting".into());
                });
            });
            let early = cx.update(|cx| {
                cx.update_global::<Self, _>(|session, _| session.connection.wait_after(lasted))
            });
            if !early.is_zero() {
                log::info!("the connection closed after {lasted:?}; waiting {early:?}");
                cx.background_executor().timer(early).await;
            }
            let mut wait = RECONNECT_FIRST;
            loop {
                let task = cx.background_spawn({
                    let address = address.clone();
                    let token = token.clone();
                    async move { RemoteTransport::connect(&address, &token) }
                });
                let connected = task.await;
                // The device may have unpaired, or paired elsewhere, while this tried.
                if cx.update(saved).is_none() {
                    return;
                }
                match connected {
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
                        log::info!("reconnecting failed: {e}");
                        cx.background_executor().timer(wait).await;
                        wait = (wait * 2).min(RECONNECT_MOST);
                    }
                }
            }
        })
        .detach();
    }

    /// Loads the chat list anew.
    pub fn reload_chats(cx: &mut App) {
        Self::load::<ListChats>(
            NoParams {},
            Loaded::Chats,
            cx,
            |session, answer| match answer {
                Ok((chats, at)) => {
                    if at >= session.order.chats_at {
                        session.order.chats_at = at;
                        session.chats.list = chats;
                    }
                }
                Err(e) => session.connection.error = Some(e.to_string()),
            },
        );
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
            ..Default::default()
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
            ..Default::default()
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
            let picked = session.chats.draft.take().unwrap_or_default();
            session.chats.draft = Some(Draft {
                project_id,
                agent: picked.agent,
                model: picked.model,
            });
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
            agent: draft.agent.clone(),
            model: draft.model.clone(),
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
                Err(e) => log::info!("unpairing on the Patchwork: {e}"),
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

    /// Calls `M`, which answers a list, off the UI thread, and hands `done` the list with when
    /// it came, or its error. The pushes taken while it loaded that came after it, and change
    /// what `loaded` holds, are taken again after `done`.
    fn load<M: Method>(
        params: M::Params,
        loaded: Loaded,
        cx: &mut App,
        done: impl FnOnce(&mut Self, Result<(M::Output, u64), ClientError>) + 'static,
    ) where
        M::Params: Send + 'static,
        M::Output: Send + 'static,
    {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        cx.update_global::<Self, _>(|session, _| session.order.loading += 1);
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call_at::<M>(&params) });
        cx.spawn(async move |cx| {
            let answer = task.await;
            cx.update(|cx| {
                // A connection made since started its own count.
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                cx.update_global::<Self, _>(|session, _| {
                    let at = answer.as_ref().ok().map(|(_, at)| *at);
                    done(session, answer);
                    if let Some(at) = at {
                        session.take_again(&loaded, at);
                    }
                    session.order.loading = session.order.loading.saturating_sub(1);
                    if session.order.loading == 0 {
                        session.order.since.clear();
                    }
                });
            });
        })
        .detach();
    }

    /// Takes in a round of what the connection sent, and says what it showed to be behind.
    fn take(&mut self, round: Vec<Arrival>) -> Behind {
        let mut behind = Behind::default();
        for arrival in round {
            let (at, push) = match arrival {
                Arrival::Push { at, push } => (at, push),
                Arrival::Gap => {
                    behind.everything = true;
                    self.messages.forget_kept();
                    continue;
                }
            };
            if self.order.is_behind(at, &push) {
                continue;
            }
            if self.order.loading > 0 {
                self.order.since.push((at, push.clone()));
            }
            if let Some(chat_id) = self.apply(push)
                && !self.order.messages_loading.contains(&chat_id)
                && !behind.chats.contains(&chat_id)
            {
                behind.chats.push(chat_id);
            }
        }
        behind
    }

    /// Takes again the pushes that came after `at` and change what `loaded` holds, which was
    /// just loaded and so lost them.
    fn take_again(&mut self, loaded: &Loaded, at: u64) {
        let since = std::mem::take(&mut self.order.since);
        for (came, push) in &since {
            if *came > at && loaded.takes(push) {
                let _ = self.apply(push.clone());
            }
        }
        self.order.since = since;
    }

    /// Keeps when chat `chat_id`'s messages came, and forgets it for the chats whose messages
    /// are no longer held.
    fn loaded_messages_at(&mut self, chat_id: &str, at: u64) {
        self.order.messages_at.insert(chat_id.to_string(), at);
        let (chats, messages) = (&self.chats, &self.messages);
        self.order
            .messages_at
            .retain(|id, _| id == chat_id || chats.is_open(id) || messages.has_kept(id));
    }

    /// Takes in one push, handing each part to its store. Returns the chat whose messages the
    /// push showed to be behind, to load again.
    fn apply(&mut self, push: Push) -> Option<String> {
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
            Push::MessageAppended(appended) => {
                let open = self.chats.is_open(&appended.chat_id);
                if self.messages.append(open, &appended) == Appended::Missed {
                    return Some(appended.chat_id);
                }
            }
            Push::MessageDeleted(gone) => {
                self.messages.remove(&gone.id);
                self.approvals.forget_message(&gone.id);
            }
        }
        None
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
    use patchwork_protocol::messages::{Message, MessageStatus, Part, Role};
    use patchwork_protocol::pushes::{MessageAppended, Push};

    use super::{Behind, Loaded, Session};
    use crate::Pairing;
    use crate::transport::Arrival;

    fn reply(text: &str) -> Message {
        Message {
            id: "m".into(),
            chat_id: "a".into(),
            role: Role::Assistant,
            parts: vec![Part::Text { text: text.into() }],
            status: MessageStatus::Streaming,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
            background: Vec::new(),
        }
    }

    fn upserted(at: u64, text: &str) -> Arrival {
        Arrival::Push {
            at,
            push: Push::MessageUpserted(reply(text)),
        }
    }

    fn appended(at: u64, from: usize, text: &str) -> Arrival {
        Arrival::Push {
            at,
            push: Push::MessageAppended(MessageAppended {
                chat_id: "a".into(),
                id: "m".into(),
                part: 0,
                at: from,
                text: text.into(),
            }),
        }
    }

    fn open_on(chat_id: &str) -> Session {
        let mut session = Session::default();
        session.chats.open = Some(chat_id.into());
        session
    }

    #[test]
    fn a_push_older_than_the_loaded_messages_does_not_put_them_back() {
        let mut session = open_on("a");
        session.messages.list = vec![reply("Hello there")];
        session.loaded_messages_at("a", 5);
        assert_eq!(session.take(vec![upserted(3, "Hel")]), Behind::default());
        assert_eq!(session.messages.list, vec![reply("Hello there")]);
        session.take(vec![upserted(6, "Hello there, you")]);
        assert_eq!(session.messages.list, vec![reply("Hello there, you")]);
    }

    #[test]
    fn pushes_taken_while_messages_load_outlast_the_older_answer() {
        let mut session = open_on("a");
        session.messages.list = vec![reply("Hel")];
        session.order.loading = 1;
        session.take(vec![appended(7, 3, "lo"), appended(8, 5, " there")]);
        assert_eq!(session.messages.list, vec![reply("Hello there")]);
        // The answer was sent before both pushes and is taken after them.
        session.messages.list = vec![reply("Hel")];
        session.loaded_messages_at("a", 6);
        session.take_again(&Loaded::Messages("a".into()), 6);
        assert_eq!(session.messages.list, vec![reply("Hello there")]);
        // One sent between them has the first push's text already.
        session.messages.list = vec![reply("Hello")];
        session.take_again(&Loaded::Messages("a".into()), 7);
        assert_eq!(session.messages.list, vec![reply("Hello there")]);
    }

    #[test]
    fn text_added_to_a_message_not_held_loads_its_chat_again_once() {
        let mut session = open_on("a");
        let behind = session.take(vec![appended(1, 3, "lo"), appended(2, 5, "!")]);
        assert_eq!(behind.chats, ["a"]);
        assert!(!behind.everything);
        session.order.messages_loading.insert("a".into());
        assert_eq!(session.take(vec![appended(3, 6, "?")]), Behind::default());
        let mut elsewhere = open_on("b");
        assert_eq!(
            elsewhere.take(vec![appended(1, 3, "lo")]),
            Behind::default(),
            "a chat with nothing held has nothing to load again"
        );
    }

    #[test]
    fn missed_pushes_load_everything_again() {
        let mut session = open_on("a");
        session.messages.keep("b", Vec::new());
        let behind = session.take(vec![Arrival::Gap, upserted(4, "Hi")]);
        assert!(behind.everything);
        assert!(!session.messages.has_kept("b"));
        assert_eq!(session.messages.list, vec![reply("Hi")]);
    }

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
