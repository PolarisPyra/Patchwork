//! The client store: a Patchwork's projects and chats, the open chat's messages, the approvals
//! waiting, the paired devices, and how the connection stands, kept current from a
//! [`RemoteTransport`].

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::{mpsc, oneshot};
use futures::{FutureExt as _, StreamExt as _};
use gpui::{App, AppContext as _, BorrowAppContext as _, Global};
use patchwork_protocol::app::{DesktopUpdate, ServerInfo, SyncVersions};
use patchwork_protocol::chats::SubscribeChatParams;
use patchwork_protocol::devices::{DeviceAbout, DeviceParams};
use patchwork_protocol::methods::{
    DescribeDevice, GetServerInfo, ListDevices, RevokeDevice, SubscribeChat,
};
use patchwork_protocol::pushes::{Appended, Push};
use patchwork_protocol::turns::SendParams;
use patchwork_protocol::{Capabilities, Features, Method, NoParams};

use crate::diagnostics::ConnectionLog;
use crate::stores::{
    AgentsStore, AppActivity, ApprovalsStore, ChatsStore, ConnectionState, DevicesStore,
    MessagesStore, NetworkState, Pairing, RemoteProjectsStore, UsageStore,
};
use crate::transport::{Arrival, ClientError, Ended, RemoteTransport};

/// How long the session waits before its second try to open a lost socket again. The first try
/// is made at once, and each wait after is twice the one before.
const RECONNECT_FIRST: Duration = Duration::from_millis(250);
/// The longest it waits between tries.
const RECONNECT_MOST: Duration = Duration::from_secs(5);
/// How long the app may stay in the background before returning replaces its socket.
const RESUME_RECONNECT_AFTER: Duration = Duration::from_secs(3);

/// What the pairing screen says once the Patchwork unpaired this device from its side.
const UNPAIRED_THERE: &str =
    "This phone was unpaired on the computer. To use it again, pair with a new code";

/// Last verified server generation and per-resource versions committed after each list loaded.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SyncCheckpoint {
    pub(crate) generation: String,
    pub(crate) chats: Option<u64>,
    pub(crate) open_messages: Option<(String, u64)>,
    pub(crate) approvals: Option<u64>,
    pub(crate) projects: Option<u64>,
    pub(crate) settings: Option<u64>,
    pub(crate) updates: Option<u64>,
}

/// A Patchwork as a client sees it, reached through a [`RemoteTransport`]. A GPUI global: screens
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
    /// The briefs of the chats brought into a message.
    pub handoffs: crate::stores::HandoffsStore,
    /// The Patchwork's version and platform, loaded on each connect.
    pub server: Option<ServerInfo>,
    /// Where updating Patchwork on the computer stands, once loaded.
    pub desktop_update: Option<DesktopUpdate>,
    /// Why the last ask to update the computer failed.
    pub desktop_update_error: Option<String>,
    pub(crate) polling_desktop_update: bool,
    /// What this device is: its model, system and app version, which it tells the Patchwork
    /// on pairing and on each connect so its list of devices shows more than a name.
    pub about: DeviceAbout,
    /// What keeps a loaded list and the pushes around it in the order the Patchwork sent them.
    pub(crate) order: Order,
    /// What happened to the connection, for the diagnostics Settings copies.
    pub log: ConnectionLog,
    /// The last message whose send failed, with its id, so sending it again reuses the id.
    pub(crate) unsent: Option<SendParams>,
    /// The composer text on its way to the Patchwork.
    pub(crate) drafts: crate::ops::DraftSync,
    /// The `(connection_id, chat_id)` last sent to `chats.subscribe`, to skip redundant RPCs.
    pub(crate) subscribed_chat: Option<(u64, Option<String>)>,
    /// Number of user turn sends currently in flight so backgrounding does not pause reconnects.
    pub(crate) active_sends: usize,
    /// Last verified server generation and per-resource versions committed by successful loads.
    pub(crate) last_sync: Option<SyncCheckpoint>,
    /// Target `(generation, versions)` returned by the latest `server.info` response.
    pub(crate) sync_target: Option<(String, SyncVersions)>,
    /// Set on a sequence gap or malformed known push so the next reload forces a full snapshot.
    pub(crate) sync_uncertain: bool,
}

impl Global for Session {}

/// What a loaded list holds, which is what pushes it has to be put in order with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Loaded {
    /// The chats.
    Chats,
    /// One chat's messages.
    Messages(String),
    Approvals,
}

impl Loaded {
    /// Whether `push` changes what this list holds.
    fn takes(&self, push: &Push) -> bool {
        match (self, push) {
            (Self::Chats, Push::ChatUpserted(_) | Push::ChatDeleted(_))
            | (
                Self::Approvals,
                Push::MessageUpserted(_)
                | Push::MessageDeleted(_)
                | Push::ChatUpserted(_)
                | Push::ChatDeleted(_),
            ) => true,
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
pub(crate) struct Order {
    /// How many lists are loading.
    pub(crate) loading: usize,
    /// The pushes taken while one is, each with when it came.
    pub(crate) since: Vec<(u64, Push)>,
    /// When the chats last loaded were asked for.
    pub(crate) chats_at: u64,
    /// When each chat's messages last loaded were asked for.
    pub(crate) messages_at: HashMap<String, u64>,
    /// The chats whose messages are loading.
    pub(crate) messages_loading: HashSet<String>,
    /// The chats whose older history page is currently loading.
    pub(crate) older_loading: HashSet<String>,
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
            Push::ChatDeleted(_)
            | Push::MessageDeleted(_)
            | Push::UpdateChanged(_)
            | Push::ProjectsChanged
            | Push::SettingsChanged(_) => false,
        }
    }

    pub(crate) fn is_behind_messages(&self, at: u64, chat_id: &str) -> bool {
        self.messages_at
            .get(chat_id)
            .is_some_and(|loaded| at < *loaded)
    }
}

/// What a round of pushes showed to be behind, to load again.
#[derive(Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent follow-up refresh flags collected in one push round"
)]
struct Behind {
    /// Pushes were missed, so every list is.
    everything: bool,
    projects: bool,
    approvals: bool,
    /// The chats whose messages are.
    chats: Vec<String>,
    mark_read: Vec<String>,
    sync_subscription: bool,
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

    /// Takes answers and pushes from `transport`, reached at `address`, and loads its projects,
    /// its chats and the open chat's messages. With the device's `token`, it connects again
    /// whenever the socket closes.
    pub fn connect(
        transport: Arc<RemoteTransport>,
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
                    Self::handle_behind(behind, cx);
                });
            }
        })
        .detach();
        let watchable = token.is_some().then(|| Arc::clone(&transport));
        let id = cx.update_global::<Self, _>(|session, _| {
            // What was kept came over another connection, and may have changed since.
            session.order = Order::default();
            session.approvals.version = 0;
            session.clear_in_flight_loads();
            session.connection.connection_id = session.connection.connection_id.wrapping_add(1);
            let id = session.connection.connection_id;
            session.connection.transport = Some(transport);
            session.connection.token = token;
            session.connection.resume_target = None;
            session.connection.reachability.reconnect_paused = false;
            session
                .log
                .note(now_ms(), format!("connected to {address}"));
            session.connection.pairing = Pairing::Connected(address);
            session.connection.error = None;
            id
        });
        if let Some(transport) = watchable {
            Self::watch(&transport, id, cx);
        }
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
                    session
                        .log
                        .note(now_ms(), format!("pairing with {address} failed: {e}"));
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
            session.connection.resume_target = Some((address.clone(), token.clone()));
            session.connection.reachability.reconnect_paused = false;
        });
        cx.spawn(async move |cx| {
            // The computer may be off or away for now, so this keeps trying for as long as the
            // screen shows its own state, and stops once the person pairs by hand.
            let mut shown = Pairing::Connecting;
            let mut wait = RECONNECT_FIRST;
            let mut attempt = 0_u32;
            loop {
                let pause = cx.update(|cx| {
                    let session = Self::get(cx);
                    if session.connection.pairing != shown {
                        return Some(false);
                    }
                    if session.should_pause_reconnect() {
                        cx.update_global::<Self, _>(|session, _| {
                            session.connection.reachability.reconnect_paused = true;
                        });
                        return Some(true);
                    }
                    None
                });
                if let Some(paused) = pause {
                    if paused {
                        cx.update(|cx| {
                            cx.update_global::<Self, _>(|session, _| {
                                session.log.note(
                                    now_ms(),
                                    "paused initial connect while backgrounded or offline",
                                );
                            });
                        });
                    }
                    return;
                }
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
                                session
                                    .log
                                    .note(now_ms(), format!("connecting to {address} failed: {e}"));
                                session.connection.pairing = shown.clone();
                            });
                        });
                        let delay = jittered(wait, attempt, 0);
                        attempt = attempt.saturating_add(1);
                        cx.background_executor().timer(delay).await;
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

    /// Commits a freshly loaded resource version to `last_sync` when the server generation still
    /// matches `generation`.
    pub(crate) fn commit_sync(
        &mut self,
        generation: &str,
        update: impl FnOnce(&mut SyncCheckpoint),
    ) {
        if let Some(checkpoint) = self.last_sync.as_mut()
            && checkpoint.generation == generation
        {
            update(checkpoint);
        }
    }

    /// Loads `server.info` first to verify capability compatibility, and when compatible refreshes
    /// only stale resources (when the server reports monotonic `generation` and `versions`) or
    /// falls back to a full snapshot on server restart, gap, or older servers.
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
                        let plan = cx.update_global::<Self, _>(|session, _| {
                            let plan = compatible.then(|| session.plan_reload(&info));
                            session.server = Some(info);
                            session.connection.error = None;
                            plan
                        });
                        if let Some(plan) = plan {
                            Self::execute_reload(plan, cx);
                        }
                    }
                    Err(e) => {
                        cx.update_global::<Self, _>(|session, _| {
                            session
                                .log
                                .note(now_ms(), format!("loading server info failed: {e}"));
                            session.connection.error = Some(e.short());
                        });
                    }
                }
            });
        })
        .detach();
    }

    fn plan_reload(&mut self, info: &ServerInfo) -> ReloadPlan {
        let (Some(generation), Some(versions)) = (info.generation.as_ref(), info.versions) else {
            self.last_sync = None;
            self.sync_target = None;
            self.sync_uncertain = false;
            return ReloadPlan::Full;
        };
        self.sync_target = Some((generation.clone(), versions));
        let reset = self.sync_uncertain
            || self
                .last_sync
                .as_ref()
                .is_none_or(|cp| cp.generation != *generation);
        if reset {
            self.sync_uncertain = false;
            self.messages.forget_kept();
            self.last_sync = Some(SyncCheckpoint {
                generation: generation.clone(),
                ..SyncCheckpoint::default()
            });
            return ReloadPlan::Full;
        }
        let Some(cp) = self.last_sync.as_ref() else {
            return ReloadPlan::Full;
        };
        let chats = cp.chats != Some(versions.chats);
        if chats {
            self.messages.forget_kept();
        }
        let open = self.chats.open.clone();
        let open_messages = open.and_then(|id| {
            let stale = chats || cp.open_messages.as_ref() != Some(&(id.clone(), versions.chats));
            stale.then_some(id)
        });
        ReloadPlan::Selective {
            projects: cp.projects != Some(versions.projects) || !self.projects.loaded,
            chats,
            approvals: cp.approvals != Some(versions.approvals),
            open_messages,
            agents: self.agents.list.is_empty(),
            settings: cp.settings != Some(versions.settings) || self.agents.default_agent.is_none(),
            updates: cp.updates != Some(versions.updates)
                || (info.has_feature(Features::UPDATES) && self.desktop_update.is_none()),
        }
    }

    fn execute_reload(plan: ReloadPlan, cx: &mut App) {
        Self::sync_chat_subscription(cx);
        match plan {
            ReloadPlan::Full => Self::reload_lists(cx),
            ReloadPlan::Selective {
                projects,
                chats,
                approvals,
                open_messages,
                agents,
                settings,
                updates,
            } => {
                if projects {
                    if let Some(open) = Self::get(cx).chats.open.clone() {
                        Self::load_messages(open, cx);
                    }
                    Self::load_projects(cx);
                }
                if chats {
                    Self::reload_chats(cx);
                }
                if approvals {
                    Self::reload_approvals(cx);
                }
                if let Some(open) = open_messages {
                    Self::load_messages(open, cx);
                }
                if agents {
                    Self::load_agent_list(cx);
                }
                if settings {
                    Self::load_settings(cx);
                }
                if updates {
                    Self::load_desktop_update(cx);
                }
            }
        }
    }

    /// Loads the projects, chats, and open chat's messages once compatibility has been verified.
    fn reload_lists(cx: &mut App) {
        if let Some(open) = Self::get(cx).chats.open.clone() {
            Self::load_messages(open, cx);
        }
        Self::load_projects(cx);
        Self::reload_chats(cx);
        Self::reload_approvals(cx);
        Self::load_agents(cx);
        Self::load_desktop_update(cx);
    }

    /// Whether the connected Patchwork server supports visible-chat detail subscriptions.
    #[must_use]
    pub(crate) fn supports_chat_subscriptions(&self) -> bool {
        self.server
            .as_ref()
            .is_some_and(|info| info.capabilities.has_feature(Features::CHAT_SUBSCRIPTIONS))
    }

    /// Keeps the server's per-socket message subscription aligned with the currently open chat.
    pub(crate) fn sync_chat_subscription(cx: &mut App) {
        let target = {
            let session = Self::get(cx);
            if session.connection.transport.is_none() || !session.supports_chat_subscriptions() {
                return;
            }
            let desired = (session.connection.connection_id, session.chats.open.clone());
            if session.subscribed_chat.as_ref() == Some(&desired) {
                return;
            }
            desired
        };
        let chat_id = target.1.clone();
        cx.update_global::<Self, _>(|session, _| {
            session.subscribed_chat = Some(target.clone());
        });
        Self::call_then::<SubscribeChat>(
            SubscribeChatParams { chat_id },
            cx,
            move |session, answer| {
                if answer.is_err() && session.subscribed_chat.as_ref() == Some(&target) {
                    session.subscribed_chat = None;
                }
            },
        );
    }

    /// Opens `transport`'s socket again once it closes, while it is the session's transport.
    /// A refused token ends the session: the device has to pair again.
    fn watch(transport: &Arc<RemoteTransport>, id: u64, cx: &mut App) {
        let (ended, closed) = oneshot::channel();
        transport.on_close(Box::new(move |how| {
            let _ = ended.send(how);
        }));
        let opened = Instant::now();
        cx.spawn(async move |cx| {
            let Ok(how) = closed.await else {
                return;
            };
            let lasted = opened.elapsed();
            let saved = |cx: &mut App| {
                Self::get(cx)
                    .connection
                    .saved_for(id)
                    .map(|(address, token)| (address.to_string(), token.to_string()))
            };
            let Some((address, token)) = cx.update(saved) else {
                return;
            };
            if how == Ended::Unauthorized {
                cx.update(Self::unpaired_there);
                return;
            }
            let early = cx.update(|cx| {
                cx.update_global::<Self, _>(|session, _| {
                    if session.connection.connection_id == id {
                        session.connection.transport = None;
                        session.clear_in_flight_loads();
                        session.connection.error = Some("Reconnecting".into());
                        session
                            .log
                            .note(now_ms(), format!("the connection closed after {lasted:?}"));
                    }
                    session.connection.wait_after(lasted)
                })
            });
            if !early.is_zero() {
                log::info!("the connection closed after {lasted:?}; waiting {early:?}");
            }
            cx.update(|cx| Self::reconnect_loop(address, token, id, early, cx));
        })
        .detach();
    }

    /// Keeps trying to open a socket at `address` with `token` while `id` is the current
    /// connection. Each failed try waits longer with jitter, up to [`RECONNECT_MOST`], and pauses
    /// when backgrounded without active work or when the device is offline.
    fn reconnect_loop(address: String, token: String, id: u64, early: Duration, cx: &mut App) {
        cx.spawn(async move |cx| {
            let check = |cx: &mut App| -> ReconnectCheck {
                let session = Self::get(cx);
                if session.connection.saved_for(id).is_none() {
                    return ReconnectCheck::Stop;
                }
                if session.should_pause_reconnect() {
                    cx.update_global::<Self, _>(|session, _| {
                        session.connection.reachability.reconnect_paused = true;
                        session
                            .log
                            .note(now_ms(), "paused reconnect while backgrounded or offline");
                    });
                    return ReconnectCheck::Pause;
                }
                ReconnectCheck::Proceed
            };
            if !early.is_zero() {
                if cx.update(check) != ReconnectCheck::Proceed {
                    return;
                }
                cx.background_executor().timer(jittered(early, 0, id)).await;
            }
            let mut wait = RECONNECT_FIRST;
            let mut attempt = 0_u32;
            loop {
                if cx.update(check) != ReconnectCheck::Proceed {
                    return;
                }
                let task = cx.background_spawn({
                    let address = address.clone();
                    let token = token.clone();
                    async move { RemoteTransport::connect(&address, &token) }
                });
                let connected = task.await;
                // The device may have unpaired, or paired elsewhere, while this tried.
                if cx.update(|cx| Self::get(cx).connection.saved_for(id).is_none()) {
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
                        cx.update(|cx| {
                            cx.update_global::<Self, _>(|session, _| {
                                session
                                    .log
                                    .note(now_ms(), format!("reconnecting failed: {e}"));
                            });
                        });
                        if cx.update(check) != ReconnectCheck::Proceed {
                            return;
                        }
                        let delay = jittered(wait, attempt, id);
                        attempt = attempt.saturating_add(1);
                        cx.background_executor().timer(delay).await;
                        wait = (wait * 2).min(RECONNECT_MOST);
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn has_active_send(&self) -> bool {
        self.active_sends > 0 || self.drafts.pending_send.is_some()
    }

    pub(crate) fn should_pause_reconnect(&self) -> bool {
        self.connection
            .should_pause_reconnect(self.has_active_send())
    }

    /// Wakes a paused or waiting reconnect loop immediately when foregrounded or back online.
    fn wake_reconnect(reason: &'static str, cx: &mut App) {
        let (paused_allowed, connected, saved, resume_target) = {
            let session = Self::get(cx);
            (
                session.should_pause_reconnect(),
                session.connection.transport.is_some(),
                session
                    .connection
                    .saved()
                    .map(|(address, token)| (address.to_string(), token.to_string())),
                (session.connection.reachability.reconnect_paused
                    && matches!(
                        session.connection.pairing,
                        Pairing::Connecting | Pairing::Failed(_)
                    ))
                .then(|| session.connection.resume_target.clone())
                .flatten(),
            )
        };
        if paused_allowed || connected {
            return;
        }
        if let Some((address, token)) = saved {
            let (id, old) = cx.update_global::<Self, _>(|session, _| {
                session.connection.connection_id = session.connection.connection_id.wrapping_add(1);
                let id = session.connection.connection_id;
                let old = session.connection.transport.take();
                session.connection.reachability.reconnect_paused = false;
                session.clear_in_flight_loads();
                session.connection.error = Some("Reconnecting".into());
                session.log.note(now_ms(), reason);
                (id, old)
            });
            drop(old);
            Self::reconnect_loop(address, token, id, Duration::ZERO, cx);
        } else if let Some((address, token)) = resume_target {
            cx.update_global::<Self, _>(|session, _| {
                session.connection.reachability.reconnect_paused = false;
                session.log.note(now_ms(), reason);
            });
            Self::resume(address, token, cx);
        }
    }

    /// Tracks whether the platform host has truly backgrounded the app (e.g. Android `onStop`,
    /// not transient `onPause` from permission dialogs). When `keep_alive` is false and no send
    /// is in flight, reconnect loops pause cleanly until foregrounded again.
    pub fn set_backgrounded(backgrounded: bool, keep_alive: bool, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.connection.reachability.activity = if backgrounded {
                AppActivity::Background { keep_alive }
            } else {
                AppActivity::Foreground
            };
        });
        if !backgrounded {
            Self::wake_reconnect("returned to the foreground; resuming connection", cx);
        }
    }

    /// Handles a real OS network availability or transport change from the platform host.
    pub fn on_network_changed(available: bool, cx: &mut App) {
        let (transport, backgrounded_idle) = cx.update_global::<Self, _>(|session, _| {
            session.connection.reachability.network = if available {
                NetworkState::Online
            } else {
                NetworkState::Offline
            };
            session.log.note(
                now_ms(),
                if available {
                    "network changed and is available"
                } else {
                    "network became unavailable"
                },
            );
            let idle_bg = matches!(
                session.connection.reachability.activity,
                AppActivity::Background { keep_alive: false }
            ) && !session.has_active_send();
            if available && idle_bg {
                session.connection.reachability.network_changed_while_paused = true;
            }
            (session.connection.transport.clone(), idle_bg)
        });
        if !available || backgrounded_idle {
            return;
        }
        let Some(transport) = transport else {
            Self::wake_reconnect("network changed; retrying connection", cx);
            return;
        };
        let source = Arc::downgrade(&transport);
        cx.spawn(async move |cx| {
            let alive = cx
                .background_spawn(async move { transport.probe().is_ok() })
                .await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                if alive {
                    Self::reload(cx);
                }
            });
        })
        .detach();
    }

    /// Called when the app returns to the foreground after `away`. A socket left stale by the
    /// OS is probed and replaced at once, and the lists and open chat are refreshed so the
    /// screen catches up with what changed while it was in the background.
    pub fn on_resume(away: Duration, cx: &mut App) {
        let (transport, network_changed) = cx.update_global::<Self, _>(|session, _| {
            session.connection.reachability.activity = AppActivity::Foreground;
            let network_changed =
                std::mem::take(&mut session.connection.reachability.network_changed_while_paused);
            (session.connection.transport.clone(), network_changed)
        });
        let Some(transport) = transport else {
            Self::wake_reconnect("returned to the foreground; retrying the connection", cx);
            return;
        };
        if away < RESUME_RECONNECT_AFTER && !network_changed {
            Self::reload(cx);
            return;
        }
        let source = Arc::downgrade(&transport);
        cx.spawn(async move |cx| {
            let alive = cx
                .background_spawn(async move { transport.probe().is_ok() })
                .await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                if alive {
                    Self::reload(cx);
                }
            });
        })
        .detach();
    }

    /// Clears transient per-connection loading flags without discarding cached model or usage data.
    pub(crate) fn clear_in_flight_loads(&mut self) {
        self.agents.clear_loading();
        self.usage.clear_loading();
        self.subscribed_chat = None;
        self.order.older_loading.clear();
        self.messages.loading_older = false;
    }

    /// Starts the session over, unpaired, keeping what this device says about itself.
    pub(crate) fn start_over(&mut self) {
        let activity = self.connection.reachability.activity;
        let network = self.connection.reachability.network;
        *self = Self {
            about: std::mem::take(&mut self.about),
            log: std::mem::take(&mut self.log),
            ..Self::default()
        };
        self.connection.reachability.activity = activity;
        self.connection.reachability.network = network;
    }

    /// Starts the session over, unpaired, because the Patchwork refused this device's token: it
    /// was unpaired there, so this device forgets the Patchwork too and says why.
    fn unpaired_there(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.start_over();
            session
                .log
                .note(now_ms(), "the Patchwork refused this device's token");
            session.connection.error = Some(UNPAIRED_THERE.into());
        });
    }

    /// Unpairs this device: forgets the Patchwork at once, and asks it, off the UI thread, to
    /// forget this device's token too. The session starts over, unpaired.
    pub fn unpair(cx: &mut App) {
        let connection = &Self::get(cx).connection;
        let transport = connection.transport.clone();
        let token = connection.token.clone();
        cx.update_global::<Self, _>(|session, _| {
            session.start_over();
            session.log.note(now_ms(), "unpaired this device");
        });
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
    pub(crate) fn call<M: Method>(
        params: M::Params,
        cx: &mut App,
        done: impl FnOnce(&mut Self, M::Output) + 'static,
    ) where
        M::Params: Send + 'static,
        M::Output: Send + 'static,
    {
        Self::call_then::<M>(params, cx, |session, answer| match answer {
            Ok(output) => done(session, output),
            Err(e) => session.connection.error = Some(e.short()),
        });
    }

    /// Calls `M`, a change the lists already show, off the UI thread. A failure keeps its error
    /// and loads everything again, so the lists show what the Patchwork still has.
    pub(crate) fn change<M: Method<Output = ()>>(params: M::Params, cx: &mut App)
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
                        session.connection.error = Some(e.short());
                    });
                    Self::reload(cx);
                }
            });
        })
        .detach();
    }

    /// Calls `M` off the UI thread and hands its answer or its error to `done`, while the
    /// session still calls through the same transport.
    pub(crate) fn call_then<M: Method>(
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
    pub(crate) fn load<M: Method>(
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
                let (ok, behind) = cx.update_global::<Self, _>(|session, _| {
                    let at = answer.as_ref().ok().map(|(_, at)| *at);
                    if at.is_some() {
                        session.connection.error = None;
                    }
                    done(session, answer);
                    let mut behind =
                        at.map_or_else(Behind::default, |at| session.take_again(&loaded, at));
                    if matches!(loaded, Loaded::Chats)
                        && let Some(open) = session.chats.open.clone()
                        && session.chats.find(&open).is_some_and(|c| c.unread)
                    {
                        session.chats.update(&open, |c| c.unread = false);
                        if !behind.mark_read.contains(&open) {
                            behind.mark_read.push(open);
                        }
                    }
                    session.order.loading = session.order.loading.saturating_sub(1);
                    if session.order.loading == 0 {
                        session.order.since.clear();
                    }
                    (at.is_some(), behind)
                });
                Self::handle_behind(behind, cx);
                if ok && matches!(loaded, Loaded::Chats) {
                    Self::prefetch_recent(cx, 4);
                }
            });
        })
        .detach();
    }

    /// Drops cached message histories for non-open chats under memory pressure.
    pub fn forget_kept_messages(cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| session.messages.forget_kept());
    }

    /// Takes in a round of what the connection sent, and says what it showed to be behind.
    fn take(&mut self, round: Vec<Arrival>) -> Behind {
        let mut behind = Behind::default();
        for arrival in round {
            let (at, push) = match arrival {
                Arrival::Push { at, push } => (at, push),
                Arrival::Gap => {
                    self.sync_uncertain = true;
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
            self.apply(push, &mut behind);
        }
        behind
    }

    fn handle_behind(behind: Behind, cx: &mut App) {
        if behind.everything {
            Self::reload(cx);
        } else {
            if behind.projects {
                Self::load_projects(cx);
            }
            if behind.approvals {
                Self::reload_approvals(cx);
            }
        }
        for chat_id in behind.chats {
            Self::load_messages(chat_id, cx);
        }
        for chat_id in behind.mark_read {
            Self::mark_read(chat_id, cx);
        }
        if behind.sync_subscription {
            Self::sync_chat_subscription(cx);
        }
    }

    pub(crate) fn is_archived(&self, chat_id: &str) -> bool {
        self.chats
            .list
            .iter()
            .any(|c| c.id == chat_id && c.archived_at.is_some())
    }

    pub(crate) fn prune_archived_approvals(&mut self) {
        let archived: HashSet<&str> = self
            .chats
            .list
            .iter()
            .filter(|c| c.archived_at.is_some())
            .map(|c| c.id.as_str())
            .collect();
        if !archived.is_empty() {
            self.approvals.list.retain(|a| {
                !archived.contains(a.chat_id.as_str())
                    && !a
                        .parent_chat_id
                        .as_deref()
                        .is_some_and(|parent| archived.contains(parent))
            });
        }
    }

    fn take_again(&mut self, loaded: &Loaded, at: u64) -> Behind {
        let since = std::mem::take(&mut self.order.since);
        let mut behind = Behind::default();
        for (came, push) in &since {
            if *came > at && loaded.takes(push) {
                if matches!(loaded, Loaded::Approvals) {
                    self.apply_approval_push(push, &mut behind);
                } else {
                    self.apply(push.clone(), &mut behind);
                }
            }
        }
        self.order.since = since;
        behind
    }

    fn apply_approval_push(&mut self, push: &Push, behind: &mut Behind) {
        match push {
            Push::ChatUpserted(chat) => {
                if chat.archived_at.is_some() {
                    self.approvals.forget_chat(&chat.id);
                }
            }
            Push::ChatDeleted(gone) => {
                self.approvals.forget_chat(&gone.id);
            }
            Push::MessageUpserted(message) => {
                if self.is_archived(&message.chat_id) {
                    self.approvals.forget_message(&message.id);
                    return;
                }
                let unlisted = self.order.chats_at > 0
                    && !self.chats.list.iter().any(|c| c.id == message.chat_id);
                self.approvals.note(message);
                if unlisted {
                    behind.approvals = true;
                }
            }
            Push::MessageDeleted(gone) => {
                self.approvals.forget_message(&gone.id);
            }
            Push::MessageAppended(_)
            | Push::UpdateChanged(_)
            | Push::ProjectsChanged
            | Push::SettingsChanged(_) => {}
        }
    }

    /// Keeps when chat `chat_id`'s messages came, and forgets it for the chats whose messages
    /// are no longer held.
    pub(crate) fn loaded_messages_at(&mut self, chat_id: &str, at: u64) {
        self.order.messages_at.insert(chat_id.to_string(), at);
        let (chats, messages) = (&self.chats, &self.messages);
        self.order
            .messages_at
            .retain(|id, _| id == chat_id || chats.is_open(id) || messages.has_kept(id));
    }

    /// Takes in one push, handing each part to its store. Returns the chat whose messages the
    /// push showed to be behind, to load again.
    fn apply(&mut self, push: Push, behind: &mut Behind) {
        match push {
            Push::ChatUpserted(mut chat) => {
                if chat.archived_at.is_some() {
                    self.approvals.forget_chat(&chat.id);
                }
                if self.supports_chat_subscriptions() && !self.chats.is_open(&chat.id) {
                    let detail_may_have_changed = self.chats.find(&chat.id).is_none_or(|prev| {
                        prev.updated_at != chat.updated_at
                            || prev.status != chat.status
                            || prev.unread != chat.unread
                            || prev.goal_running != chat.goal_running
                    });
                    if detail_may_have_changed {
                        self.order.messages_at.remove(&chat.id);
                    }
                }
                self.drafts.keep_typed(&mut chat);
                if self.chats.is_open(&chat.id) && chat.unread {
                    chat.unread = false;
                    if !behind.mark_read.contains(&chat.id) {
                        behind.mark_read.push(chat.id.clone());
                    }
                }
                self.chats.upsert(chat);
            }
            Push::ChatDeleted(gone) => {
                self.approvals.forget_chat(&gone.id);
                self.messages.forget(&gone.id);
                if self.chats.remove(&gone.id) {
                    self.messages.clear();
                    behind.sync_subscription = true;
                }
            }
            Push::MessageUpserted(message) => {
                let archived = self.is_archived(&message.chat_id);
                let unlisted = self.order.chats_at > 0
                    && !self.chats.list.iter().any(|c| c.id == message.chat_id);
                if archived {
                    self.approvals.forget_message(&message.id);
                } else {
                    self.approvals.note(&message);
                }
                if self.chats.is_open(&message.chat_id) {
                    self.messages.upsert(message);
                } else if !unlisted
                    && (!self.supports_chat_subscriptions()
                        || self.order.messages_at.contains_key(&message.chat_id))
                {
                    self.messages.upsert_kept(message);
                }
                if unlisted && !archived {
                    behind.approvals = true;
                }
            }
            Push::MessageAppended(appended) => {
                let open = self.chats.is_open(&appended.chat_id);
                let stale_kept = !open
                    && self.messages.has_kept(&appended.chat_id)
                    && !self.order.messages_at.contains_key(&appended.chat_id);
                if (stale_kept || self.messages.append(open, &appended) == Appended::Missed)
                    && !self.order.messages_loading.contains(&appended.chat_id)
                    && !behind.chats.contains(&appended.chat_id)
                {
                    behind.chats.push(appended.chat_id);
                }
            }
            Push::MessageDeleted(gone) => {
                self.messages.remove(&gone.id);
                self.approvals.forget_message(&gone.id);
            }
            Push::UpdateChanged(update) => {
                self.desktop_update_error = None;
                self.desktop_update = Some(update);
            }
            Push::ProjectsChanged => {
                behind.projects = true;
            }
            Push::SettingsChanged(settings) => {
                self.agents.default_agent = Some(settings.default_agent);
                self.agents.default_models = settings.default_models;
                self.agents.show_thoughts = settings.show_thoughts;
                self.projects.sort = settings.project_sort;
            }
        }
    }
}
/// The time now, in milliseconds since the Unix epoch, as the Patchwork stamps its chats.
pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReconnectCheck {
    Proceed,
    Pause,
    Stop,
}

enum ReloadPlan {
    Full,
    Selective {
        projects: bool,
        chats: bool,
        approvals: bool,
        open_messages: Option<String>,
        agents: bool,
        settings: bool,
        updates: bool,
    },
}

/// Applies ±25% jitter to a reconnect backoff duration to avoid synchronized retry loops.
fn jittered(base: Duration, attempt: u32, id: u64) -> Duration {
    if base.is_zero() {
        return base;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::from(d.subsec_nanos()));
    let mixed = nanos
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(id.wrapping_mul(1_442_695_040_888_963_407))
        .wrapping_add(u64::from(attempt).wrapping_mul(2_246_822_519));
    let permille = 750 + (mixed % 501);
    let ms = u64::try_from(base.as_millis()).unwrap_or(u64::MAX);
    Duration::from_millis(ms.saturating_mul(permille) / 1000)
}
