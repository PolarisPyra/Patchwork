//! How far a client is with reaching a Patchwork.

use std::sync::{Arc, Weak};
use std::time::Duration;

use patchwork_protocol::devices::Device;

use crate::transport::RemoteTransport;

/// How far the client is with reaching a Patchwork.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Pairing {
    /// Not paired yet.
    #[default]
    Unpaired,
    /// Claiming a code and connecting.
    Connecting,
    /// Connected to the Patchwork at this address.
    Connected(String),
    /// Pairing or connecting failed, for this reason.
    Failed(String),
}

/// Whether the app is currently visible to the user or backgrounded by the OS.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AppActivity {
    #[default]
    Foreground,
    Background {
        keep_alive: bool,
    },
}

/// Last known OS network availability reported by the platform host.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum NetworkState {
    #[default]
    Online,
    Offline,
}

/// Foreground/background and network availability state used to pause unused reconnect loops
/// while backgrounded or offline and wake promptly when returning.
#[derive(Debug, Default)]
pub(crate) struct Reachability {
    pub(crate) activity: AppActivity,
    pub(crate) network: NetworkState,
    pub(crate) network_changed_while_paused: bool,
    pub(crate) reconnect_paused: bool,
}

/// The transport a client calls through, how pairing stands, and the last call that failed.
#[derive(Default)]
pub struct ConnectionState {
    pub(crate) transport: Option<Arc<RemoteTransport>>,
    /// The paired device's token, which connects again without a new code.
    pub(crate) token: Option<String>,
    /// How pairing stands.
    pub pairing: Pairing,
    /// The last call that failed, for a screen to show.
    pub error: Option<String>,
    /// How long the last connection that closed early was made to wait for the next.
    pub(crate) retry: Duration,
    /// Identifies the current connection attempt, so an old socket's watcher or a call on it
    /// cannot act on the session after a newer connection replaces it.
    pub(crate) connection_id: u64,
    /// Saved `(address, token)` target for an initial `Session::resume` attempt so it can wake
    /// after being paused while backgrounded or offline.
    pub(crate) resume_target: Option<(String, String)>,
    /// Platform activity and network reachability state.
    pub(crate) reachability: Reachability,
}

/// How long a connection lasts before it counts as one that held.
const HELD: Duration = Duration::from_secs(10);
/// The first wait after a connection that closed early; each after is twice the one before.
const RETRY_FIRST: Duration = Duration::from_millis(500);
/// The longest such wait.
const RETRY_MOST: Duration = Duration::from_secs(30);

impl std::fmt::Debug for ConnectionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionState")
            .field("connected", &self.transport.is_some())
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("pairing", &self.pairing)
            .field("error", &self.error)
            .field("retry", &self.retry)
            .field("connection_id", &self.connection_id)
            .field(
                "resume_target",
                &self.resume_target.as_ref().map(|(addr, _)| addr),
            )
            .field("reachability", &self.reachability)
            .finish()
    }
}

impl ConnectionState {
    /// Whether the client calls through `transport`, so what it answers still counts.
    pub(crate) fn is_through(&self, transport: &Weak<RemoteTransport>) -> bool {
        // A transport that is gone may share its address with a newer one.
        transport.strong_count() > 0
            && self
                .transport
                .as_ref()
                .is_some_and(|t| std::ptr::addr_eq(Arc::as_ptr(t), transport.as_ptr()))
    }

    /// How long to wait before connecting again after a connection that `lasted` this long. One
    /// that held is opened again at once. One that closed early, as when what it loads breaks
    /// it each time, waits longer every time, so it is not opened and lost in a tight loop.
    pub(crate) fn wait_after(&mut self, lasted: Duration) -> Duration {
        self.retry = if lasted >= HELD {
            Duration::ZERO
        } else {
            (self.retry * 2).clamp(RETRY_FIRST, RETRY_MOST)
        };
        self.retry
    }

    #[must_use]
    pub fn is_online(&self) -> bool {
        self.transport.is_some() && matches!(self.pairing, Pairing::Connected(_))
    }

    /// Whether `device` is this one: its token starts with the hint the Patchwork keeps of it.
    #[must_use]
    pub fn is_this_device(&self, device: &Device) -> bool {
        !device.token_hint.is_empty()
            && self
                .token
                .as_ref()
                .is_some_and(|token| token.starts_with(&device.token_hint))
    }

    /// The address and token to connect with again, once paired.
    #[must_use]
    pub fn saved(&self) -> Option<(&str, &str)> {
        match (&self.pairing, &self.token) {
            (Pairing::Connected(address), Some(token)) => Some((address, token)),
            _ => None,
        }
    }

    /// The address and token to connect with again, when `id` is still the current connection.
    #[must_use]
    pub(crate) fn saved_for(&self, id: u64) -> Option<(&str, &str)> {
        (self.connection_id == id).then(|| self.saved()).flatten()
    }

    /// Whether reconnect loops should pause instead of retrying in the background or offline.
    #[must_use]
    pub(crate) fn should_pause_reconnect(&self, active_sends: bool) -> bool {
        self.reachability.network == NetworkState::Offline
            || (matches!(
                self.reachability.activity,
                AppActivity::Background { keep_alive: false }
            ) && !active_sends)
    }
}
