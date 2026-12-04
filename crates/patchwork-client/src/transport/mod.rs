//! How a client reaches a Patchwork: a [`Transport`].
//!
//! A transport speaks `patchwork-protocol`. [`RemoteTransport`] reaches a Patchwork over its
//! socket, as the phone does. The desktop holds its `Core` in the same process and calls it
//! directly, through the stores in [`crate::local`], so it has no transport.

// Rust guideline compliant 2026-10-09

mod error;
mod remote;

use patchwork_protocol::Method;
use patchwork_protocol::pushes::Push;

pub use error::ClientError;
pub use remote::RemoteTransport;

/// An answer's `result` as the JSON text it came in, and when it came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// The JSON text of the answer's `result`.
    pub result: String,
    /// Where the answer came among everything the connection sent, counted up from one. What
    /// has a higher number came later, so a push with one is newer than this answer.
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

/// A Patchwork a client calls methods on and takes pushes from.
pub trait Transport: Send + Sync + 'static {
    /// Calls `method` with `params`, as JSON text, and waits for its answer.
    ///
    /// # Errors
    ///
    /// Returns the error the Patchwork answered with, or why it could not be reached.
    fn call_json(&self, method: &str, params: String) -> Result<Answered, ClientError>;

    /// Hands `sink` every push from now on, for as long as the transport lives.
    fn subscribe(&self, sink: PushSink);

    /// Tells `told` how the connection ended, at once when it already has.
    fn on_close(&self, told: CloseSink);
}

impl dyn Transport {
    /// Calls the typed method `M`.
    ///
    /// # Errors
    ///
    /// Returns the error the Patchwork answered with, why it could not be reached, or that its
    /// answer is not `M`'s.
    pub fn call<M: Method>(&self, params: &M::Params) -> Result<M::Output, ClientError> {
        self.call_at::<M>(params).map(|(output, _)| output)
    }

    /// Calls the typed method `M`, and says when its answer came, as [`Answered::at`] has it.
    ///
    /// # Errors
    ///
    /// Returns the error the Patchwork answered with, why it could not be reached, or that its
    /// answer is not `M`'s.
    pub fn call_at<M: Method>(&self, params: &M::Params) -> Result<(M::Output, u64), ClientError> {
        let params =
            patchwork_protocol::encode_params_json::<M>(params).map_err(ClientError::Rpc)?;
        let answered = self.call_json(M::NAME, params)?;
        patchwork_protocol::decode_output_json::<M>(&answered.result)
            .map(|output| (output, answered.at))
            .map_err(ClientError::Rpc)
    }
}
