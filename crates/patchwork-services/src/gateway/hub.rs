//! The running gateway: a connection per enabled chat app, each on its own thread, and the queue
//! of chat events that go back out to them.

use crate::platform::Locked;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

pub(crate) use crate::core::gateway::Place;

use super::notify::Notice;
use super::platform::Platform;
use super::types::{Connector, Incoming, Listener, Status};
use crate::core::Core;
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::chats::Message;

/// How long a connection waits before its first retry; each failure doubles it.
const FIRST_RETRY: Duration = Duration::from_secs(5);

/// The longest a connection waits between retries.
const MAX_RETRY: Duration = Duration::from_secs(60);

/// How long a connection waits before opening again after the platform ended it cleanly.
const RECONNECT: Duration = Duration::from_secs(1);

/// How often a waiting connection checks whether it should stop.
const STOP_CHECK: Duration = Duration::from_millis(250);

/// The gateway's connections and what it remembers while Patchwork runs.
#[derive(Default)]
pub struct Hub {
    state: Mutex<State>,
    /// Feeds the thread that sends bound chats' events to their chats, once the gateway has
    /// started.
    events: Mutex<Option<Sender<Out>>>,
    /// Lock-free mirror of `events.is_some()` so idle event delivery avoids cloning and locking.
    forwarding: AtomicBool,
    /// Monotonic counter bumped whenever connection status, visiting, or usage changes.
    version: AtomicU64,
    /// Held while the connections are stopped and opened, so two restarts cannot overlap.
    pub(super) restarting: Mutex<()>,
}

/// The gateway's connections in this process.
pub(crate) static HUB: std::sync::LazyLock<Hub> = std::sync::LazyLock::new(Hub::default);

impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hub").finish_non_exhaustive()
    }
}

/// What the gateway remembers while Patchwork runs.
#[derive(Default)]
pub(super) struct State {
    pub links: HashMap<Platform, Link>,
    pub statuses: HashMap<Platform, Status>,
    /// The pairing code Settings shows, and when it stops working, in epoch milliseconds.
    pub code: Option<(String, u64)>,
    /// How many wrong guesses the pairing code has had.
    pub wrong_codes: u32,
    /// Senders already told how to pair, so a stranger hears it once.
    pub told: HashSet<(Platform, String)>,
    pub told_order: VecDeque<(Platform, String)>,
    pub conversations: HashMap<(Platform, String), Conversation>,
    pub answered: HashMap<String, (Platform, String, Instant)>,
    /// The requests sent to chat apps from chats no conversation continues, oldest first.
    pub notices: Vec<Notice>,
    /// The messages taken lately, oldest first, so one a chat app delivers twice is taken once.
    pub seen: VecDeque<Seen>,
    /// The chat each chat's agent is working with this turn, by the chat's id, for the
    /// chats a conversation talks to.
    pub visiting: HashMap<String, String>,
    /// When the conversations of each chat last asked for a reply or got one, by the
    /// chat's id, in epoch milliseconds.
    pub used: HashMap<String, u64>,
    /// The chat each chat's agent last worked with and when, in epoch milliseconds, by the
    /// chat's id. The next turn is told it so that "it" and "that" find it.
    pub subject: HashMap<String, (String, u64)>,
}

/// A message the gateway took.
pub(super) struct Seen {
    pub platform: Platform,
    pub conversation: String,
    /// The platform's id of the message, or its sender and text when the platform gives none.
    pub key: String,
    /// Whether `key` is the platform's id.
    pub by_id: bool,
    pub at: Instant,
}

/// What the forwarding thread sends out to chat apps.
pub(super) enum Out {
    /// A chat event a chat app may need to hear about.
    Event(ChatEventEnvelope),
    /// A message the person sent to a chat, from the computer or from a chat app.
    Sent {
        chat_id: String,
        message: Message,
        /// The conversation it came from, which already shows it.
        from: Option<(Platform, String)>,
    },
}

/// What a conversation on a chat app asked for that applies later.
#[derive(Default)]
pub(super) struct Conversation {
    /// Where its next new chat opens, chosen with `/new`; none opens it where the settings say.
    pub project: Option<Place>,
}

pub(super) struct Link {
    pub connector: Arc<dyn Connector>,
    pub stop: Arc<AtomicBool>,
    pub outbound: Sender<Box<dyn FnOnce() + Send>>,
}

const ANSWERED_TTL: Duration = Duration::from_secs(600);
const ANSWERED_MAX: usize = 512;
const STATE_MAP_MAX: usize = 512;

impl State {
    pub(super) fn record_told(&mut self, key: (Platform, String)) -> bool {
        if !self.told.insert(key.clone()) {
            return false;
        }
        self.told_order.push_back(key);
        while self.told.len() > STATE_MAP_MAX {
            if let Some(oldest) = self.told_order.pop_front() {
                self.told.remove(&oldest);
            } else {
                break;
            }
        }
        true
    }

    pub(super) fn set_conversation_project(
        &mut self,
        key: (Platform, String),
        project: Option<Place>,
    ) {
        if project.is_none() {
            self.conversations.remove(&key);
            return;
        }
        if self.conversations.len() >= STATE_MAP_MAX
            && !self.conversations.contains_key(&key)
            && let Some(evict) = self
                .conversations
                .iter()
                .find(|(_, c)| c.project.is_none())
                .or_else(|| self.conversations.iter().next())
                .map(|(k, _)| k.clone())
        {
            self.conversations.remove(&evict);
        }
        self.conversations.entry(key).or_default().project = project;
    }

    pub(super) fn record_used(&mut self, chat_id: String, at: u64) {
        if self.used.len() >= STATE_MAP_MAX
            && !self.used.contains_key(&chat_id)
            && let Some(oldest) = self
                .used
                .iter()
                .min_by_key(|(_, ts)| **ts)
                .map(|(k, _)| k.clone())
        {
            self.used.remove(&oldest);
        }
        self.used.insert(chat_id, at);
    }

    pub(super) fn record_subject(&mut self, caller: String, target: String, at: u64) {
        if self.subject.len() >= STATE_MAP_MAX
            && !self.subject.contains_key(&caller)
            && let Some(oldest) = self
                .subject
                .iter()
                .min_by_key(|(_, (_, ts))| *ts)
                .map(|(k, _)| k.clone())
        {
            self.subject.remove(&oldest);
        }
        self.subject.insert(caller, (target, at));
    }
}

impl Hub {
    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        self.state.locked()
    }

    pub(super) fn record_answered(
        &self,
        approval_id: String,
        platform: Platform,
        conversation: String,
    ) {
        let now = Instant::now();
        let mut state = self.lock();
        state
            .answered
            .retain(|_, (_, _, at)| now.saturating_duration_since(*at) < ANSWERED_TTL);
        if state.answered.len() >= ANSWERED_MAX
            && let Some(oldest) = state
                .answered
                .iter()
                .min_by_key(|(_, (_, _, at))| *at)
                .map(|(k, _)| k.clone())
        {
            state.answered.remove(&oldest);
        }
        state
            .answered
            .insert(approval_id, (platform, conversation, now));
    }

    pub(super) fn clear_answered_if(
        &self,
        approval_id: &str,
        platform: Platform,
        conversation: &str,
    ) {
        let mut state = self.lock();
        if state
            .answered
            .get(approval_id)
            .is_some_and(|(p, c, _)| *p == platform && c == conversation)
        {
            state.answered.remove(approval_id);
        }
    }

    pub(super) fn enqueue(&self, platform: Platform, job: impl FnOnce() + Send + 'static) {
        let tx = self
            .lock()
            .links
            .get(&platform)
            .map(|link| link.outbound.clone());
        if let Some(tx) = tx {
            let _ = tx.send(Box::new(job));
        } else {
            job();
        }
    }

    /// The connection to `platform`, while it runs.
    pub(super) fn connector(&self, platform: Platform) -> Option<Arc<dyn Connector>> {
        self.lock()
            .links
            .get(&platform)
            .map(|link| Arc::clone(&link.connector))
    }

    /// Records where `platform`'s connection stands, unless that connection was stopped.
    fn set_status(&self, platform: Platform, stop: &AtomicBool, status: Status) {
        let mut state = self.lock();
        if !stop.load(Ordering::Relaxed) {
            state.statuses.insert(platform, status);
            self.bump_version();
        }
    }

    /// Stops every connection.
    pub(super) fn stop_all(&self) {
        let mut state = self.lock();
        for (_, link) in state.links.drain() {
            link.stop.store(true, Ordering::Relaxed);
        }
        if !state.statuses.is_empty() {
            state.statuses.clear();
            self.bump_version();
        }
    }

    /// Monotonic counter of hub state changes affecting [`Core::chat_chat_apps`] or
    /// [`Core::gateway_status`].
    pub(crate) fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub(super) fn bump_version(&self) {
        self.version.fetch_add(1, Ordering::Release);
    }

    /// Whether the thread that sends events out was started.
    pub(super) fn forwarding(&self) -> bool {
        self.forwarding.load(Ordering::Acquire)
    }

    pub(super) fn set_forwarder(&self, sender: Sender<Out>) {
        *self.events.locked() = Some(sender);
        self.forwarding.store(true, Ordering::Release);
    }

    /// Passes on an event a chat app may need to hear about.
    pub(crate) fn observe(&self, event: &ChatEventEnvelope) {
        if !self.forwarding() || !event.event.reaches_chat_apps() {
            return;
        }
        self.send(Out::Event(event.clone()));
    }

    /// Shows a message the person sent to `chat_id` in the chats that continue it, except the
    /// conversation `from` it came from.
    pub(crate) fn mirror(
        &self,
        chat_id: String,
        message: &Message,
        from: Option<(Platform, &str)>,
    ) {
        if !self.forwarding() {
            return;
        }
        self.send(Out::Sent {
            chat_id,
            message: message.clone(),
            from: from.map(|(platform, conversation)| (platform, conversation.to_string())),
        });
    }

    fn send(&self, out: Out) {
        if let Some(sender) = self.events.locked().as_ref() {
            // The forwarding thread only ends with the server, so a failed send has no reader.
            let _ = sender.send(out);
        }
    }
}

pub(super) fn spawn(core: &Arc<Core>, platform: Platform, connector: Arc<dyn Connector>) {
    let stop = Arc::new(AtomicBool::new(false));
    let (out_tx, out_rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
    if let Err(error) = std::thread::Builder::new()
        .name(format!("gateway-send-{}", platform.id()))
        .spawn(move || {
            while let Ok(job) = out_rx.recv() {
                job();
            }
        })
    {
        log::error!(error:% = error; "could not start a gateway sender thread: {{error}}");
    }
    let mut state = HUB.lock();
    state.statuses.insert(platform, Status::Connecting);
    HUB.bump_version();
    state.links.insert(
        platform,
        Link {
            connector: Arc::clone(&connector),
            stop: Arc::clone(&stop),
            outbound: out_tx,
        },
    );
    drop(state);
    let weak = Arc::downgrade(core);
    let spawned = std::thread::Builder::new()
        .name(format!("gateway-{}", platform.id()))
        .spawn(move || run(&weak, platform, connector.as_ref(), &stop));
    if let Err(error) = spawned {
        log::error!(error:% = error; "could not start a gateway connection: {{error}}");
    }
}

fn run(core: &Weak<Core>, platform: Platform, connector: &dyn Connector, stop: &AtomicBool) {
    let mut retry = FIRST_RETRY;
    while !stop.load(Ordering::Relaxed) {
        let Some(hub) = core.upgrade() else {
            return;
        };
        HUB.set_status(platform, stop, Status::Connecting);
        hub.connection_changed();
        drop(hub);
        let reached = AtomicBool::new(false);
        let connected = |name: String| {
            reached.store(true, Ordering::Relaxed);
            log::info!(platform = platform.id(), name:% = name; "gateway connected to {{platform}} as {{name}}");
            if let Some(hub) = core.upgrade() {
                HUB.set_status(platform, stop, Status::Connected(name));
                hub.connection_changed();
                hub.flush_pending_approvals(Some(platform));
            }
        };
        let inbox = |message: Incoming| {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if let Some(hub) = core.upgrade() {
                hub.gateway_incoming(&message);
            }
        };
        let result = connector.listen(&Listener {
            stop,
            connected: &connected,
            inbox: &inbox,
        });
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if reached.load(Ordering::Relaxed) {
            retry = FIRST_RETRY;
        }
        match result {
            Ok(()) => pause(RECONNECT, stop),
            Err(error) => {
                log::warn!(platform = platform.id(), error:% = error; "gateway lost {{platform}}: {{error}}");
                if let Some(hub) = core.upgrade() {
                    HUB.set_status(platform, stop, Status::Error(error.to_string()));
                    hub.connection_changed();
                }
                pause(retry, stop);
                retry = (retry * 2).min(MAX_RETRY);
            }
        }
    }
}

/// Sleeps for `time`, or until `stop` is set.
pub(super) fn pause(time: Duration, stop: &AtomicBool) {
    let mut left = time;
    while !left.is_zero() && !stop.load(Ordering::Relaxed) {
        let nap = left.min(STOP_CHECK);
        std::thread::sleep(nap);
        left -= nap;
    }
}

impl Core {
    pub(super) fn connection_changed(&self) {
        self.emit(ChatEventEnvelope {
            chat_id: String::new(),
            event: ChatEvent::ChatAppsChanged,
        });
    }
}
