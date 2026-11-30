//! What goes wrong calling a Patchwork.

// Rust guideline compliant 2026-10-09

use thiserror::Error;

/// Why a call to a Patchwork failed.
#[derive(Debug, Error)]
pub enum ClientError {
    /// The address is malformed or not `http`, `https`, `ws` or `wss`.
    #[error("invalid server url: {0}")]
    InvalidUrl(String),

    /// An HTTP request failed on its way.
    #[error("http request failed: {0}")]
    Http(#[source] Box<ureq::Error>),

    /// The server answered an HTTP request with a status other than 200.
    #[error("http status {status}: {body}")]
    HttpStatus {
        /// The status code.
        status: u16,
        /// The answer's body.
        body: String,
    },

    /// The socket failed.
    #[error("websocket error: {0}")]
    WebSocket(#[source] Box<tungstenite::Error>),

    /// Reading or writing the connection failed.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    /// A frame's JSON did not read or write.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    /// The token was refused (HTTP 401 or socket close code 4401).
    #[error("unauthorized: {0}")]
    Unauthorized(String),

    /// The Patchwork answered with an error, or its answer was not the method's.
    #[error("{0}")]
    Rpc(String),

    /// A frame was neither an answer nor a push.
    #[error("unexpected frame: {0}")]
    UnexpectedFrame(String),

    /// The connection closed, with the close code when the server gave one.
    #[error("connection closed (code: {0:?})")]
    Closed(Option<u16>),
}

impl ClientError {
    /// Why reaching the Patchwork at `address` failed, in words for the person pairing.
    ///
    /// Names what to check: that Patchwork is open, that it lets devices on the network
    /// connect, the network, or the address. The Patchwork's own messages, such as a wrong
    /// code, are already worded for people and pass through.
    #[must_use]
    pub fn explain(&self, address: &str) -> String {
        use std::io::ErrorKind;
        let kind = match self {
            Self::Http(error) => match error.as_ref() {
                ureq::Error::ConnectionFailed => Some(ErrorKind::ConnectionRefused),
                ureq::Error::Timeout(_) => Some(ErrorKind::TimedOut),
                ureq::Error::HostNotFound => Some(ErrorKind::NotFound),
                ureq::Error::Io(io) => Some(io.kind()),
                _ => None,
            },
            Self::WebSocket(error) => match error.as_ref() {
                tungstenite::Error::Io(io) => Some(io.kind()),
                _ => None,
            },
            Self::Io(io) => Some(io.kind()),
            _ => None,
        };
        match (self, kind) {
            (_, Some(ErrorKind::ConnectionRefused)) => format!(
                "Nothing is answering at {address}. On the computer, check that Patchwork is \
                 open and that Settings › Devices › Let devices on my network connect is on. \
                 Restart Patchwork after turning it on."
            ),
            (
                _,
                Some(
                    ErrorKind::TimedOut
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::ConnectionReset
                    | ErrorKind::ConnectionAborted,
                ),
            ) => format!(
                "{address} did not answer. Check that the phone and the computer are on the \
                 same network, and that no firewall on the computer blocks Patchwork."
            ),
            (_, Some(ErrorKind::NotFound)) => {
                format!("No computer was found at {address}. Check the address.")
            }
            (Self::InvalidUrl(_), _) => {
                format!("{address} is not an address. It looks like http://192.168.1.5:7703.")
            }
            (Self::Unauthorized(_), _) => {
                "The computer no longer knows this phone. Pair it again.".to_string()
            }
            (Self::Rpc(message), _) => message.clone(),
            (Self::HttpStatus { status, .. }, _) => format!(
                "Something at {address} answered, but not as Patchwork does (HTTP {status}). \
                 Check the address and port."
            ),
            _ => format!("Could not connect to {address}: {self}"),
        }
    }
}

impl From<ureq::Error> for ClientError {
    fn from(error: ureq::Error) -> Self {
        Self::Http(Box::new(error))
    }
}

impl From<tungstenite::Error> for ClientError {
    fn from(error: tungstenite::Error) -> Self {
        Self::WebSocket(Box::new(error))
    }
}

#[cfg(test)]
mod tests {
    use super::ClientError;

    const AT: &str = "http://192.168.1.5:7703";

    #[test]
    fn a_refused_connection_says_what_to_check_on_the_computer() {
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        let said = ClientError::from(ureq::Error::Io(refused)).explain(AT);
        assert!(said.starts_with("Nothing is answering at http://192.168.1.5:7703."));
        assert!(said.contains("Let devices on my network connect"));
    }

    #[test]
    fn a_silent_address_points_at_the_network() {
        let silent = std::io::Error::from(std::io::ErrorKind::TimedOut);
        assert!(ClientError::Io(silent).explain(AT).contains("same network"));
    }

    #[test]
    fn the_computers_own_message_passes_through() {
        let wrong = ClientError::Rpc("That code is wrong or has expired".into());
        assert_eq!(wrong.explain(AT), "That code is wrong or has expired");
    }

    #[test]
    fn a_refused_token_asks_to_pair_again() {
        let refused = ClientError::Unauthorized("Unauthorized".into());
        assert!(refused.explain(AT).contains("Pair it again"));
    }
}
