//! How far a client is with reaching a Patchwork.

// Rust guideline compliant 2026-10-09

use std::sync::{Arc, Weak};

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
}

impl std::fmt::Debug for ConnectionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionState")
            .field("connected", &self.transport.is_some())
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("pairing", &self.pairing)
            .field("error", &self.error)
            .finish()
    }
}

impl ConnectionState {
    /// Whether the client has a transport to call through.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.transport.is_some()
    }

    /// Whether the client calls through `transport`, so what it answers still counts.
    pub(crate) fn is_through(&self, transport: &Weak<dyn Transport>) -> bool {
        // A transport that is gone may share its address with a newer one.
        transport.strong_count() > 0
            && self
                .transport
                .as_ref()
                .is_some_and(|t| std::ptr::addr_eq(Arc::as_ptr(t), transport.as_ptr()))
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
