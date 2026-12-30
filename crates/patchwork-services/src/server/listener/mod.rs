//! The listening socket and the connections it takes: one thread a connection, each answering one
//! HTTP request or serving one WebSocket, and one thread that turns changes into pushes for every
//! open socket.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use patchwork_protocol::app::SyncVersions;
use patchwork_protocol::pushes::Push;
use patchwork_socket::Waker;
use crate::platform::{Error, Locked};
use tungstenite::Utf8Bytes;

use super::pairing::{self, Guesses};
use super::sends::Sends;
use crate::core::Core;
use crate::core::persistence::Store;
use super::rpc::Touched;
use super::{ServerInfo, pair_link_for};

mod answers;
mod interfaces;
mod pushes;
mod requests;
mod socket;

use interfaces::{cached_network_addresses, network_addresses};
use pushes::{downgrade_expired, push_changes, push_data, push_frame_with_data};
use requests::accept;

/// The port the server listens on when it is free.
///
/// A development build has its own, so it and the installed app never trade ports with the order
/// they are launched in, and a paired device always reaches the one it paired with.
pub const DEFAULT_PORT: u16 = if cfg!(debug_assertions) { 7704 } else { 7703 };

/// How many ports after the wanted one are tried when it is taken.
pub(super) const NEARBY_PORTS: u16 = 16;

/// The most connections served at once. Each has a thread; a client that opens more than this is
/// misbehaving, and the extra ones are closed.
const MAX_CONNECTIONS: usize = 64;

/// How long a connection may take to send its request before it is dropped, so a client that
/// connects and says nothing does not keep a thread.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a client may say nothing before it is asked whether it is still there. Longer than
/// a client of this build stays quiet, so it is the older ones that are asked.
const QUIET: Duration = Duration::from_secs(45);

/// How long a client has to answer that before its socket is closed and its thread freed.
const SILENT: Duration = Duration::from_secs(30);

/// How long a closing socket waits for each frame of the client's answer.
const CLOSE_POLL: Duration = Duration::from_millis(50);

/// How long writing to a client may block before it is given up on.
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// The largest WebSocket message taken: a 50 MB base64-encoded upload fits with its envelope.
const MAX_MESSAGE: usize = 80 * 1024 * 1024;

/// The least time between two rounds of pushes: the events of a burst, such as a streaming
/// reply's text, are gathered into one round. Short enough that a reply still reads as streaming.
const GATHER: Duration = Duration::from_millis(16);

/// How long a change that comes after a quiet spell waits for the changes made with it, so one
/// action's events go out as one round, and at once.
const SETTLE: Duration = Duration::from_millis(1);

const MAX_IN_FLIGHT: usize = 8;

/// Maximum queued concurrent reads waiting behind the `MAX_IN_FLIGHT` workers on one socket.
const MAX_QUEUED_READS: usize = 32;

/// Maximum queued ordered commands waiting on one socket's command worker.
const MAX_QUEUED_COMMANDS: usize = 64;

/// Maximum queued outgoing frames per socket before disconnecting a stalled slow consumer.
const MAX_OUTGOING_FRAMES: usize = 512;

/// Maximum queued outgoing bytes per socket when frames are already pending.
const MAX_OUTGOING_BYTES: usize = 32 * 1024 * 1024;

/// The most streaming messages whose last push is remembered, to send only what they gained.
const REMEMBERED: usize = 256;

/// How long a closing socket waits for the client to answer the close.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// The close code a socket gets when its token is wrong or was revoked, signalling the client to
/// stop reconnecting.
const UNAUTHORIZED: u16 = 4401;

/// The close code a socket gets when the server is stopping; the client reconnects.
const GOING_AWAY: u16 = 1001;

/// The close code a socket gets when the server could not check its token; the client reconnects.
const SERVER_ERROR: u16 = 1011;

/// The close code a socket gets when its device's scopes changed; the client reconnects and is let
/// in with the new ones.
const RESCOPED: u16 = 4000;

/// Binding options for starting a [`Server`].
#[derive(Debug, Clone)]
pub struct Options {
    /// The port to try first; `0` lets the system choose.
    pub port: u16,
    /// The port the system chose at an earlier launch, when neither `port` nor those right after
    /// it could be had. It is tried before the system chooses again, so devices paired then find
    /// it again.
    pub fallback: Option<u16>,
    /// Listen on every address, rather than only this machine's loopback interface.
    pub network: bool,
    /// A folder of web files to serve alongside the API.
    pub web_dir: Option<PathBuf>,
}

/// The embedded RPC server. It does nothing until [`Server::start`].
#[derive(Debug, Default)]
pub struct Server {
    shared: Arc<Shared>,
}

/// What every connection's thread shares.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    /// Where the server listens, once it does.
    bound: Mutex<Option<Bound>>,
    /// Why it could not start, when it could not.
    error: Mutex<Option<String>>,
    /// The open sockets, by a number of the server's own.
    sockets: Mutex<HashMap<u64, Socket>>,
    next_socket: AtomicU64,
    /// The sequence number of the last push.
    seq: AtomicU64,
    /// Opaque identifier generated once per server instance so clients detect restarts.
    generation: OnceLock<String>,
    /// Monotonic per-resource change versions that advance even when zero sockets are connected.
    chats_version: AtomicU64,
    approvals_version: AtomicU64,
    projects_version: AtomicU64,
    settings_version: AtomicU64,
    updates_version: AtomicU64,
    /// Wrong pairing codes tried lately.
    pub guesses: Guesses,
    /// The answers to recent sends.
    pub sends: Sends,
    /// Where changes go to become pushes, once the server runs.
    touches: Mutex<Option<Sender<Touched>>>,
    /// The connections being served.
    connections: AtomicUsize,
}

/// Where the server listens and the token it was started with.
#[derive(Clone)]
struct Bound {
    port: u16,
    network: bool,
    token: String,
}

impl std::fmt::Debug for Bound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bound")
            .field("port", &self.port)
            .field("network", &self.network)
            .finish_non_exhaustive()
    }
}

/// Bounded per-socket outgoing queue so a stalled client cannot grow RAM unboundedly or block
/// broadcasts to healthy sockets.
#[derive(Debug)]
pub(super) struct OutgoingQueue {
    state: Mutex<OutgoingState>,
    waker: Waker,
}

#[derive(Debug, Default)]
struct OutgoingState {
    frames: VecDeque<Utf8Bytes>,
    bytes: usize,
    close: Option<(u16, &'static str)>,
    disconnected: bool,
}

impl OutgoingQueue {
    pub(super) fn new(waker: Waker) -> Self {
        Self {
            state: Mutex::new(OutgoingState::default()),
            waker,
        }
    }

    /// Enqueues `text` for the socket thread. If the socket's backlog exceeds the frame or byte
    /// bound, clears the backlog and marks the socket to close as a slow consumer so the client
    /// reconnects and resyncs without ever silently dropping approvals or sequence numbers.
    pub(super) fn push_text(&self, text: Utf8Bytes) -> bool {
        let mut state = self.state.locked();
        if state.disconnected || state.close.is_some() {
            return false;
        }
        let len = text.len();
        let over_frames = state.frames.len() >= MAX_OUTGOING_FRAMES;
        let over_bytes =
            !state.frames.is_empty() && state.bytes.saturating_add(len) > MAX_OUTGOING_BYTES;
        if over_frames || over_bytes {
            log::warn!(
                queued_frames = state.frames.len(),
                queued_bytes = state.bytes,
                next_bytes = len;
                "closing slow WebSocket client whose outgoing queue exceeded bounds"
            );
            state.frames.clear();
            state.bytes = 0;
            state.close = Some((GOING_AWAY, "Slow consumer"));
            drop(state);
            self.waker.wake();
            return false;
        }
        state.bytes = state.bytes.saturating_add(len);
        state.frames.push_back(text);
        drop(state);
        self.waker.wake();
        true
    }

    pub(super) fn push_close(&self, code: u16, reason: &'static str) {
        let mut state = self.state.locked();
        if state.disconnected {
            return;
        }
        state.frames.clear();
        state.bytes = 0;
        state.close = Some((code, reason));
        drop(state);
        self.waker.wake();
    }

    pub(super) fn drain(&self) -> (Vec<Utf8Bytes>, Option<(u16, &'static str)>) {
        let mut state = self.state.locked();
        let frames = state.frames.drain(..).collect();
        state.bytes = 0;
        let close = state.close.take();
        (frames, close)
    }

    pub(super) fn disconnect(&self) {
        let mut state = self.state.locked();
        state.disconnected = true;
        state.frames.clear();
        state.bytes = 0;
    }
}

/// An open WebSocket, to send to.
#[derive(Debug)]
struct Socket {
    /// The paired device it is, when it is one, so revoking the device closes it.
    device: Option<String>,
    out: Arc<OutgoingQueue>,
    /// Whether the client takes the text a streaming message gained in place of the message.
    deltas: bool,
    approval_sync: bool,
    /// Whether this client negotiated visible-chat detail subscriptions and per-socket sequencing.
    chat_subscriptions: bool,
    /// Chat ID whose message bodies and streaming deltas this socket is currently subscribed to.
    subscribed_chat: Option<String>,
    /// Per-socket contiguous push sequence used when `chat_subscriptions` is enabled.
    seq: u64,
}

impl Socket {
    /// Hands the socket's thread something to send, now.
    fn send(&self, outgoing: Outgoing) {
        match outgoing {
            Outgoing::Text(text) => {
                let _ = self.out.push_text(text);
            }
            Outgoing::Close(code, reason) => self.out.push_close(code, reason),
        }
    }

    /// Whether a socket using [`Features::CHAT_SUBSCRIPTIONS`] should receive `push`.
    ///
    /// List summaries, deletions, global notices, and messages carrying approval state changes
    /// always pass through; ordinary message bodies and streaming text deltas go only to sockets
    /// subscribed to that chat.
    fn wants_push(&self, push: &Push, gained: Option<&Push>, has_approval: bool) -> bool {
        match push {
            Push::MessageAppended(appended) => {
                self.subscribed_chat.as_deref() == Some(appended.chat_id.as_str())
            }
            Push::MessageUpserted(message) => {
                if self.subscribed_chat.as_deref() == Some(message.chat_id.as_str()) {
                    return true;
                }
                // `gained.is_some()` means only trailing prose/reasoning text changed; approvals
                // did not change, so unsubscribed sockets can skip the delta.
                gained.is_none() && has_approval
            }
            Push::ChatUpserted(_)
            | Push::ChatDeleted(_)
            | Push::MessageDeleted(_)
            | Push::UpdateChanged(_)
            | Push::ProjectsChanged
            | Push::SettingsChanged(_) => true,
        }
    }
}

/// What a socket's thread is asked to send.
#[derive(Debug)]
enum Outgoing {
    /// A frame, shared by every socket it goes to.
    Text(Utf8Bytes),
    Close(u16, &'static str),
}

/// The running server, as its threads see it.
pub(crate) struct Live {
    pub shared: Arc<Shared>,
    backend: Weak<Core>,
    /// The server's own token, made fresh at start.
    pub token: String,
    /// Whether it listens on the network.
    pub network: bool,
    port: u16,
    web_dir: Option<PathBuf>,
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live")
            .field("port", &self.port)
            .field("network", &self.network)
            .field("web_dir", &self.web_dir)
            .finish_non_exhaustive()
    }
}

impl Live {
    /// The addresses other devices reach the server at.
    pub fn urls(&self) -> Vec<String> {
        network_addresses(self.network, self.port)
            .into_iter()
            .map(|iface| iface.url)
            .collect()
    }

    /// Resolves the network `(display_name, base_url)` an incoming HTTP/WebSocket request arrived
    /// over by matching `X-Forwarded-Host` / `Host` against saved custom URLs and active network
    /// interfaces, falling back to `local_ip`. Returns `None` for pure loopback requests so
    /// pairing claims behind a localhost reverse proxy can fall back to the code's saved network.
    pub fn resolve_request_network(
        &self,
        backend: &Core,
        local_ip: Option<IpAddr>,
        request: &super::http::Request,
    ) -> Option<(String, String)> {
        let forwarded_host = request
            .header("x-forwarded-host")
            .and_then(|v| v.split(',').next())
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let host = request
            .header("host")
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let forwarded_proto = request
            .header("x-forwarded-proto")
            .and_then(|v| v.split(',').next())
            .map(str::trim)
            .filter(|p| matches!(*p, "http" | "https"));

        let custom_urls = backend.load_pair_custom_urls();
        for candidate in [forwarded_host, host].into_iter().flatten() {
            if let Some(url) = custom_urls.iter().find(|u| host_matches_url(candidate, u)) {
                return Some(("Custom".into(), url.clone()));
            }
        }

        let local_ipv4 = local_ip.and_then(|ip| match ip.to_canonical() {
            IpAddr::V4(v4) => Some(v4),
            IpAddr::V6(_) => None,
        });
        let has_non_loopback_host = [forwarded_host, host]
            .into_iter()
            .flatten()
            .any(|candidate| !is_loopback_host(candidate));
        let has_usable_local_ip =
            local_ipv4.is_some_and(|v4| !v4.is_loopback() && !v4.is_unspecified());
        if !has_non_loopback_host && !has_usable_local_ip {
            return None;
        }

        let interfaces = cached_network_addresses(self.network, self.port);
        for candidate in [forwarded_host, host].into_iter().flatten() {
            if let Some(iface) = interfaces
                .iter()
                .find(|iface| host_matches_url(candidate, &iface.url))
            {
                return Some((iface.name.clone(), iface.url.clone()));
            }
        }

        if let Some(v4) = local_ipv4
            && !v4.is_loopback()
            && let Some(iface) = interfaces
                .iter()
                .find(|iface| url_ipv4(&iface.url) == Some(v4))
        {
            return Some((iface.name.clone(), iface.url.clone()));
        }

        for candidate in [forwarded_host, host].into_iter().flatten() {
            if !is_loopback_host(candidate) {
                let scheme = forwarded_proto.unwrap_or("http");
                return Some(("Custom".into(), format!("{scheme}://{candidate}")));
            }
        }

        if let Some(v4) = local_ipv4
            && !v4.is_loopback()
            && !v4.is_unspecified()
        {
            return Some(("Network".into(), format!("http://{v4}:{}", self.port)));
        }

        None
    }
}

fn split_host_port(raw: &str) -> (&str, Option<u16>) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        if let Some((host, after)) = rest.split_once(']') {
            let port = after.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
            return (host, port);
        }
        return (trimmed, None);
    }
    if let Some((host, port_str)) = trimmed.rsplit_once(':')
        && !host.contains(':')
        && let Ok(port) = port_str.parse::<u16>()
    {
        return (host, Some(port));
    }
    (trimmed, None)
}

fn host_matches_url(raw_host: &str, url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(url) else {
        return false;
    };
    let Some(url_host) = parsed.host_str() else {
        return false;
    };
    let url_host = url_host.trim_matches(['[', ']']);
    let (req_host, req_port) = split_host_port(raw_host);
    if !req_host.eq_ignore_ascii_case(url_host) {
        return false;
    }
    match (req_port, parsed.port()) {
        (Some(rp), Some(up)) => rp == up,
        (Some(rp), None) => Some(rp) == parsed.port_or_known_default(),
        (None, Some(up)) => Some(up) == parsed.port_or_known_default(),
        (None, None) => true,
    }
}

fn url_ipv4(url: &str) -> Option<Ipv4Addr> {
    let parsed = url::Url::parse(url).ok()?;
    parsed.host_str()?.parse::<Ipv4Addr>().ok()
}

fn is_loopback_host(raw_host: &str) -> bool {
    let (host, _) = split_host_port(raw_host);
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

impl Server {
    /// Starts listening and returns the bound port. A second call while running returns the same
    /// port without rebinding.
    ///
    /// # Errors
    ///
    /// Returns an error when no port can be bound or when worker threads cannot be spawned.
    pub fn start(&self, backend: Weak<Core>, options: Options) -> Result<u16, Error> {
        let mut bound = self.shared.bound.locked();
        if let Some(b) = bound.as_ref() {
            return Ok(b.port);
        }
        let ip = if options.network {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        };
        let listener = match TcpListener::bind((ip, options.port)) {
            // Taken by another program, or, on Windows, in a range the system keeps for Hyper-V,
            // WSL or Docker, which refuses the bind with "access denied" rather than "in use".
            Err(e) if options.port != 0 => {
                log::warn!(
                    port = options.port,
                    error:% = e;
                    "port {{port}} cannot be used ({{error}}), so the server listens on the next one free"
                );
                // The ports right after are tried in order, then the one the system chose last
                // time, so the server gets the same port each launch and paired devices find it
                // again.
                (1..=NEARBY_PORTS)
                    .filter_map(|step| options.port.checked_add(step))
                    .chain(options.fallback.filter(|&port| port != 0))
                    .find_map(|port| TcpListener::bind((ip, port)).ok())
                    .map_or_else(|| TcpListener::bind((ip, 0)), Ok)
            }
            other => other,
        };
        let listener = listener.and_then(|l| l.local_addr().map(|a| (l, a.port())));
        let (listener, port) = match listener {
            Ok(found) => found,
            Err(e) => {
                log::error!(error:% = e; "the server could not listen: {{error}}");
                let message = format!("The server could not listen: {e}");
                *self.shared.error.locked() = Some(message.clone());
                return Err(message.into());
            }
        };
        let token = pairing::new_token(32);
        let live = Arc::new(Live {
            shared: Arc::clone(&self.shared),
            backend,
            token: token.clone(),
            network: options.network,
            port,
            web_dir: options.web_dir,
        });
        let (touches, changes) = mpsc::channel();
        *self.shared.touches.locked() = Some(touches);
        let pushing = Arc::clone(&live);
        let started = std::thread::Builder::new()
            .name("server-pushes".into())
            .spawn(move || push_changes(&pushing, &changes))
            .and_then(|_| {
                let accepting = Arc::clone(&live);
                std::thread::Builder::new()
                    .name("server".into())
                    .spawn(move || accept(&accepting, &listener))
            });
        if let Err(e) = started {
            let message = format!("The server could not start: {e}");
            *self.shared.error.locked() = Some(message.clone());
            return Err(message.into());
        }
        *bound = Some(Bound {
            port,
            network: options.network,
            token,
        });
        *self.shared.error.locked() = None;
        log::info!(
            port = port,
            network = options.network;
            "the server listens on port {{port}} (network: {{network}})"
        );
        Ok(port)
    }

    /// Where the server listens and its token. `saved_network` is the saved setting; `owns_data`
    /// indicates whether this instance owns the data directory.
    #[must_use]
    pub fn info(&self, saved_network: bool, owns_data: bool) -> ServerInfo {
        let Some(bound) = self.shared.bound.locked().clone() else {
            let error = if owns_data {
                self.shared
                    .error
                    .locked()
                    .clone()
                    .unwrap_or_else(|| "The server has not started.".into())
            } else {
                "Another Patchwork is running with the same data, and its server answers devices."
                    .into()
            };
            return ServerInfo {
                network: saved_network,
                error: Some(error),
                ..ServerInfo::default()
            };
        };
        let interfaces = network_addresses(bound.network, bound.port);
        let urls = interfaces.iter().map(|iface| iface.url.clone()).collect();
        ServerInfo {
            address: format!("http://127.0.0.1:{}", bound.port),
            urls,
            interfaces,
            preferred_interface: None,
            custom_urls: Vec::new(),
            token: bound.token,
            network: saved_network,
            restart_needed: saved_network != bound.network,
            error: None,
        }
    }

    /// The link that pairs a device with `code` in one step: on `base_url` when chosen, else the
    /// first reachable network address, else loopback.
    #[must_use]
    pub fn pair_link(&self, code: &str, base_url: Option<&str>) -> String {
        if let Some(base) = base_url.map(str::trim).filter(|s| !s.is_empty()) {
            return pair_link_for(base, code);
        }
        let Some(bound) = self.shared.bound.locked().clone() else {
            return String::new();
        };
        let base = network_addresses(bound.network, bound.port)
            .into_iter()
            .next()
            .map_or_else(|| format!("http://127.0.0.1:{}", bound.port), |i| i.url);
        pair_link_for(&base, code)
    }

    /// Forgets the device with `id` and closes its sockets.
    ///
    /// # Errors
    ///
    /// Returns an error when the backing store cannot be written.
    pub fn revoke(&self, store: &Store, id: &str) -> Result<(), Error> {
        self.shared.revoke(store, id)
    }

    /// Whether at least one WebSocket client is currently connected.
    #[must_use]
    pub fn has_sockets(&self) -> bool {
        !self.shared.sockets.locked().is_empty()
    }

    /// Sends `push` to every open socket now.
    pub fn broadcast(&self, push: &Push) {
        self.shared.broadcast(push, None);
    }

    /// Enqueues a chat change to be pushed to open sockets.
    pub fn touch(&self, touched: Touched) {
        self.shared.touch(touched);
    }

    /// Returns this server run's generation token and current monotonic resource versions.
    #[must_use]
    pub fn sync_state(&self) -> (String, SyncVersions) {
        let generation = self
            .shared
            .generation
            .get_or_init(|| pairing::new_token(16))
            .clone();
        let versions = SyncVersions {
            chats: self.shared.chats_version.load(Ordering::Acquire),
            approvals: self.shared.approvals_version.load(Ordering::Acquire),
            projects: self.shared.projects_version.load(Ordering::Acquire),
            settings: self.shared.settings_version.load(Ordering::Acquire),
            updates: self.shared.updates_version.load(Ordering::Acquire),
        };
        (generation, versions)
    }

    /// Records a chat (and optionally approval) mutation regardless of whether any socket is open.
    pub fn bump_chat(&self, approval_changed: bool) {
        self.shared.chats_version.fetch_add(1, Ordering::Release);
        if approval_changed {
            self.shared
                .approvals_version
                .fetch_add(1, Ordering::Release);
        }
    }

    /// Records a projects change regardless of whether any socket is open.
    pub fn bump_projects(&self) {
        self.shared.projects_version.fetch_add(1, Ordering::Release);
    }

    /// Records a client-visible settings change regardless of whether any socket is open.
    pub fn bump_settings(&self) {
        self.shared.settings_version.fetch_add(1, Ordering::Release);
    }

    /// Records a desktop update state change regardless of whether any socket is open.
    pub fn bump_updates(&self) {
        self.shared.updates_version.fetch_add(1, Ordering::Release);
    }
}

impl Shared {
    fn touch(&self, touched: Touched) {
        if let Some(touches) = self.touches.locked().as_ref() {
            // The pusher only stops with the process.
            let _ = touches.send(touched);
        }
    }

    /// The sequence number the next push gets.
    pub fn next_seq(&self) -> u64 {
        self.seq.load(Ordering::SeqCst) + 1
    }

    /// Forgets the device with `id` and closes its sockets at once.
    pub fn revoke(&self, store: &Store, id: &str) -> Result<(), Error> {
        if store.remove_device(id)? {
            log::info!(device:% = id; "revoked device {{device}}");
        }
        self.close_device(id);
        Ok(())
    }

    /// Closes the sockets of the device with `id`, telling them their token no longer works.
    pub fn close_device(&self, id: &str) {
        self.close_sockets(id, UNAUTHORIZED, "Unauthorized");
    }

    /// Closes the sockets of the device with `id` so they reconnect with its new scopes.
    pub fn reconnect_device(&self, id: &str) {
        self.close_sockets(id, RESCOPED, "Scopes changed");
    }

    fn close_sockets(&self, id: &str, code: u16, reason: &'static str) {
        for socket in self.sockets.locked().values() {
            if socket.device.as_deref() == Some(id) {
                socket.send(Outgoing::Close(code, reason));
            }
        }
    }

    /// Updates the chat whose message bodies socket `id` is subscribed to.
    pub(super) fn set_subscribed_chat(&self, id: u64, chat_id: Option<String>) {
        if let Some(socket) = self.sockets.locked().get_mut(&id) {
            socket.subscribed_chat = chat_id;
        }
    }

    /// Sends `push` to every open socket, or `gained` in its place to the sockets that take
    /// what a streaming message gained. Each payload is serialized once regardless of socket
    /// count; sockets that negotiated visible-chat subscriptions skip unsubscribed message bodies
    /// and use contiguous per-socket sequence numbers.
    fn broadcast(&self, push: &Push, gained: Option<&Push>) {
        let mut sockets = self.sockets.locked();
        if sockets.is_empty() {
            return;
        }
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (mut whole_data, mut legacy_data, mut part_data) = (None, None, None);
        let (mut whole, mut legacy, mut part) = (None, None, None);
        let has_expired = matches!(
            push,
            Push::MessageUpserted(m) if m.parts.iter().any(|p| matches!(
                p,
                patchwork_protocol::messages::Part::Approval {
                    state: patchwork_protocol::messages::ApprovalState::Expired,
                    ..
                }
            ))
        );
        let has_approval = matches!(
            push,
            Push::MessageUpserted(m) if m.parts.iter().any(|p| matches!(
                p,
                patchwork_protocol::messages::Part::Approval { .. }
            ))
        );
        for socket in sockets.values_mut() {
            if socket.chat_subscriptions && !socket.wants_push(push, gained, has_approval) {
                continue;
            }
            let frame = if socket.chat_subscriptions {
                socket.seq = socket.seq.saturating_add(1);
                let socket_seq = socket.seq;
                match gained {
                    Some(gained) if socket.deltas => {
                        let data = part_data.get_or_insert_with(|| push_data(gained));
                        push_frame_with_data(gained.name(), data, socket_seq)
                    }
                    _ if has_expired && !socket.approval_sync => {
                        let data =
                            legacy_data.get_or_insert_with(|| push_data(&downgrade_expired(push)));
                        push_frame_with_data(push.name(), data, socket_seq)
                    }
                    _ => {
                        let data = whole_data.get_or_insert_with(|| push_data(push));
                        push_frame_with_data(push.name(), data, socket_seq)
                    }
                }
            } else {
                match gained {
                    Some(gained) if socket.deltas => part
                        .get_or_insert_with(|| {
                            let data = part_data.get_or_insert_with(|| push_data(gained));
                            push_frame_with_data(gained.name(), data, seq)
                        })
                        .clone(),
                    _ if has_expired && !socket.approval_sync => legacy
                        .get_or_insert_with(|| {
                            let data = legacy_data
                                .get_or_insert_with(|| push_data(&downgrade_expired(push)));
                            push_frame_with_data(push.name(), data, seq)
                        })
                        .clone(),
                    _ => whole
                        .get_or_insert_with(|| {
                            let data = whole_data.get_or_insert_with(|| push_data(push));
                            push_frame_with_data(push.name(), data, seq)
                        })
                        .clone(),
                }
            };
            socket.send(Outgoing::Text(frame));
        }
    }
}
