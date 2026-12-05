//! The client store: a Patchwork's projects and chats, the open chat's messages, the approvals
//! waiting, the paired devices, and how the connection stands, kept current from a [`Transport`].

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::{mpsc, oneshot};
use futures::{FutureExt as _, StreamExt as _};
use gpui::{App, AppContext as _, BorrowAppContext as _, Global};
use patchwork_protocol::{Capabilities, Compatibility, Method, NoParams};
use patchwork_protocol::app::{DesktopUpdate, ServerInfo};
use patchwork_protocol::devices::{DeviceAbout, DeviceParams};
use patchwork_protocol::methods::{
    DescribeDevice, GetServerInfo, ListDevices, ListProjects, RevokeDevice,
};
use patchwork_protocol::pushes::{Appended, Push};

use crate::diagnostics::ConnectionLog;
use crate::stores::{
    AgentsStore, ApprovalsStore, ChatsStore, ConnectionState, DevicesStore, MessagesStore, Pairing,
    RemoteProjectsStore, UsageStore,
};
use crate::transport::{Arrival, ClientError, Ended, RemoteTransport, Transport};

/// How long the session waits before its second try to open a lost socket again. The first try
/// is made at once, and each wait after is twice the one before.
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
    pub(crate) polling_desktop_update: bool,
    /// What this device is: its model, system and app version, which it tells the Patchwork
    /// on pairing and on each connect so its list of devices shows more than a name.
    pub about: DeviceAbout,
    /// What keeps a loaded list and the pushes around it in the order the Patchwork sent them.
    pub(crate) order: Order,
    /// What happened to the connection, for the diagnostics Settings copies.
    pub log: ConnectionLog,
}

impl Global for Session {}

/// What a loaded list holds, which is what pushes it has to be put in order with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Loaded {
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
pub(crate) struct Order {
    /// How many lists are loading.
    pub(crate) loading: usize,
    /// The pushes taken while one is, each with when it came.
    pub(crate) since: Vec<(u64, Push)>,
    /// When the chats last loaded came.
    pub(crate) chats_at: u64,
    /// When each chat's messages last loaded came.
    pub(crate) messages_at: HashMap<String, u64>,
    /// The chats whose messages are loading.
    pub(crate) messages_loading: HashSet<String>,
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

    pub(crate) fn is_behind_messages(&self, at: u64, chat_id: &str) -> bool {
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
            session
                .log
                .note(now_ms(), format!("connected to {address}"));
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
                                session
                                    .log
                                    .note(now_ms(), format!("connecting to {address} failed: {e}"));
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
                            session
                                .log
                                .note(now_ms(), format!("loading server info failed: {e}"));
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
                    session
                        .log
                        .note(now_ms(), format!("the connection closed after {lasted:?}"));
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
                        cx.update(|cx| {
                            cx.update_global::<Self, _>(|session, _| {
                                session
                                    .log
                                    .note(now_ms(), format!("reconnecting failed: {e}"));
                            });
                        });
                        cx.background_executor().timer(wait).await;
                        wait = (wait * 2).min(RECONNECT_MOST);
                    }
                }
            }
        })
        .detach();
    }

    /// Starts the session over, unpaired, keeping what this device says about itself.
    pub(crate) fn start_over(&mut self) {
        *self = Self {
            about: std::mem::take(&mut self.about),
            log: std::mem::take(&mut self.log),
            ..Self::default()
        };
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
            Err(e) => session.connection.error = Some(e.to_string()),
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
    pub(crate) fn loaded_messages_at(&mut self, chat_id: &str, at: u64) {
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
pub(crate) fn now_ms() -> u64 {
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
