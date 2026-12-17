//! Connections to a tab: over a browser's debugging port, or to the system's web engine.
//!
//! Both speak the Chrome `DevTools` Protocol, so nothing past here tells them apart.

// Rust guideline compliant 2026-10-09

use std::net::{Shutdown, TcpStream};
use std::time::Duration;

#[cfg(any(target_os = "windows", target_os = "macos"))]
use patchwork_webview::{Display, Listener as PageListener, Speaker as PageSpeaker};
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Message, WebSocket};

use crate::core::Error;

/// Where a tab is reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Address {
    /// On a browser's debugging port, at this address.
    Port(String),
    /// In the system's web engine, under this name.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    Page(Display, String),
}

impl Address {
    /// Whether this is the address of the page `target`.
    pub(crate) fn is_of(&self, target: &str) -> bool {
        match self {
            Self::Port(address) => address.ends_with(target),
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Self::Page(_, page) => page == target,
        }
    }
}

/// The half of a connection that sends. Dropping it ends the connection.
pub(crate) enum Speaker {
    Port(Box<WebSocket<TcpStream>>),
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    Page(PageSpeaker),
}

impl Speaker {
    /// Sends one message.
    ///
    /// # Errors
    ///
    /// Returns an error when the port is closed. The [`Listener`] tells of every end.
    pub(crate) fn send(&mut self, message: String) -> Result<(), Error> {
        match self {
            Self::Port(ws) => ws
                .send(Message::text(message))
                .map_err(|e| format!("The browser tab closed: {e}"))?,
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Self::Page(page) => page.send(message),
        }
        Ok(())
    }
}

impl Drop for Speaker {
    #[cfg_attr(
        target_os = "linux",
        expect(
            irrefutable_let_patterns,
            reason = "other systems have another kind of connection"
        )
    )]
    fn drop(&mut self) {
        if let Self::Port(ws) = self {
            // This also wakes whoever reads the other half.
            let _ = ws.get_ref().shutdown(Shutdown::Both);
        }
    }
}

/// The half of a connection that hears.
pub(crate) enum Listener {
    Port(Box<WebSocket<TcpStream>>),
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    Page(PageListener, Option<Duration>),
}

impl Listener {
    /// Waits for the next message, or gives `None` when none came in the connection's time.
    ///
    /// # Errors
    ///
    /// Returns an error when the connection or the tab is closed.
    pub(crate) fn next(&mut self) -> Result<Option<tungstenite::Utf8Bytes>, Error> {
        let closed = |e: &dyn std::fmt::Display| format!("The browser tab closed: {e}");
        match self {
            Self::Port(ws) => match ws.read() {
                Ok(Message::Text(text)) => Ok(Some(text)),
                Ok(_) => Ok(None),
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    Ok(None)
                }
                Err(e) => Err(closed(&e).into()),
            },
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            Self::Page(page, patience) => page
                .next(*patience)
                .map(|text| text.map(Into::into))
                .map_err(|e| closed(&e).into()),
        }
    }
}

/// Connects to the tab at `address`, whose listener waits no longer than `patience` at a time.
///
/// # Errors
///
/// Returns an error when nothing answers there.
pub(crate) fn connect(
    address: &Address,
    patience: Option<Duration>,
) -> Result<(Speaker, Listener), Error> {
    match address {
        Address::Port(address) => {
            let host = address
                .trim_start_matches("ws://")
                .split('/')
                .next()
                .ok_or("The tab's address is not one")?;
            let failed = |e: std::io::Error| format!("Could not set up the tab's connection: {e}");
            let stream =
                TcpStream::connect(host).map_err(|e| format!("Could not reach the tab: {e}"))?;
            // Each message is small and waited for, so none should wait for a fuller packet.
            stream.set_nodelay(true).map_err(failed)?;
            // Commands are small. Grow on demand for screenshots and large replies.
            let config = WebSocketConfig::default().read_buffer_size(8192);
            let (reading, _) =
                tungstenite::client::client_with_config(address, stream, Some(config))
                    .map_err(|e| format!("Could not connect to the tab: {e}"))?;
            reading
                .get_ref()
                .set_read_timeout(patience)
                .map_err(failed)?;
            let writing = reading.get_ref().try_clone().map_err(failed)?;
            Ok((
                Speaker::Port(Box::new(WebSocket::from_raw_socket(
                    writing,
                    Role::Client,
                    Some(WebSocketConfig::default().read_buffer_size(1024)),
                ))),
                Listener::Port(Box::new(reading)),
            ))
        }
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        Address::Page(display, page) => {
            let (speaker, listener) = display
                .link(page)
                .map_err(|e| format!("Could not connect to the tab: {e}"))?;
            Ok((Speaker::Page(speaker), Listener::Page(listener, patience)))
        }
    }
}
