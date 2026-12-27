//! How a client reaches a Patchwork: a [`RemoteTransport`].
//!
//! It speaks `patchwork-protocol`. [`RemoteTransport`] reaches a Patchwork over its socket, as
//! the phone does. The desktop holds its `Core` in the same process and calls it directly,
//! through the stores in [`crate::local`], so it has no transport.

mod error;
mod remote;

use patchwork_protocol::pushes::Push;

pub use error::ClientError;
pub use remote::RemoteTransport;

/// An answer's `result` as the JSON text it came in, and when it was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// The JSON text of the answer's `result`.
    pub result: String,
    /// How many frames the connection had sent when the call was asked. A push with a higher
    /// number came after the call was asked, so the answer may have been read before it.
    pub at: u64,
}

/// What a transport hands its sink.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::large_enum_variant,
    reason = "nearly every arrival is a push, and boxing it would allocate once more for each"
)]
pub enum Arrival {
    /// A push, and where it came among everything the connection sent, as [`Answered::at`]
    /// counts it.
    Push { at: u64, push: Push },
    /// The Patchwork sent pushes that never came, so what was loaded may be behind.
    Gap,
}

/// How a connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It was lost, or closed from either side.
    Lost,
    /// The Patchwork refused the token: the device has to pair again.
    Unauthorized,
}

/// What a transport hands each push to, on a thread of its own.
pub type PushSink = Box<dyn Fn(Arrival) + Send + Sync>;

/// What a transport tells that its connection ended, once, on a thread of its own.
pub type CloseSink = Box<dyn FnOnce(Ended) + Send>;
