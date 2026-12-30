//! Talking to the endpoint: the request body, retries, and reading the streamed reply.

mod types;
mod body;
mod watch;
pub mod send;

pub(in crate::harness::agent) use send::spawn_endpoint_window;
pub(in crate::harness::agent) use types::{Call, Failure, ReasoningField, Reply};
