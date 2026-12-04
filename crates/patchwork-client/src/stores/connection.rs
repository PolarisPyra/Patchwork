//! How far a client is with reaching a Patchwork.

// Rust guideline compliant 2026-10-09

use std::sync::{Arc, Weak};
use std::time::Duration;

use patchwork_protocol::devices::Device;

use crate::transport::Transport;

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

/// The transport a client calls through, how pairing stands, and the last call that failed.
#[derive(Default)]
pub struct ConnectionState {
    pub(crate) transport: Option<Arc<dyn Transport>>,
    /// The paired device's token, which connects again without a new code.
    pub(crate) token: Option<String>,
    /// How pairing stands.
    pub pairing: Pairing,
    /// The last call that failed, for a screen to show.
    pub error: Option<String>,
    /// How long the last connection that closed early was made to wait for the next.
    pub(crate) retry: Duration,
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
            .finish()
    }
}

impl ConnectionState {
    /// Whether the client calls through `transport`, so what it answers still counts.
    pub(crate) fn is_through(&self, transport: &Weak<dyn Transport>) -> bool {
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
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::devices::Device;

    use std::time::Duration;

    use super::ConnectionState;

    fn device(hint: &str) -> Device {
        Device {
            id: "phone".into(),
            name: "Android phone".into(),
            platform: "android".into(),
            scopes: Vec::new(),
            created_at: 0,
            last_seen_at: None,
            token_hint: hint.into(),
            about: patchwork_protocol::devices::DeviceAbout::default(),
            capabilities: None,
        }
    }

    #[test]
    fn connections_that_close_early_wait_longer_each_time_until_one_holds() {
        let mut connection = ConnectionState::default();
        let early = Duration::from_millis(600);
        assert_eq!(connection.wait_after(early), Duration::from_millis(500));
        assert_eq!(connection.wait_after(early), Duration::from_secs(1));
        for _ in 0..10 {
            connection.wait_after(early);
        }
        assert_eq!(connection.wait_after(early), Duration::from_secs(30));
        assert_eq!(
            connection.wait_after(Duration::from_secs(60)),
            Duration::ZERO
        );
        assert_eq!(connection.wait_after(early), Duration::from_millis(500));
    }

    #[test]
    fn this_device_is_the_one_whose_hint_starts_the_token() {
        let connection = ConnectionState {
            token: Some("Ab3xYz-the-rest".into()),
            ..ConnectionState::default()
        };
        assert!(connection.is_this_device(&device("Ab3xYz")));
        assert!(!connection.is_this_device(&device("Qq9pLm")));
        assert!(!connection.is_this_device(&device("")));
        assert!(!ConnectionState::default().is_this_device(&device("Ab3xYz")));
    }
}
