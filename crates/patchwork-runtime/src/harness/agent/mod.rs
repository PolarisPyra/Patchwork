//! The agent loop that runs one API-provider turn as a child process.
//!
//! The harness's agent loop, for API providers: it runs one turn against an OpenAI-compatible Chat
//! Completions endpoint, calling the harness's tools until the model answers. Patchwork
//! starts it as the turn's process: the first stdin line is the turn (with the key, which so
//! stays out of the arguments and environment), later lines answer approvals and questions or
//! steer the turn, and stdout carries `api.*` events as JSON lines. Each session's
//! conversation is a file in the sessions folder: one JSON object with all of it, then one for the
//! messages each later save added.

mod calls;
mod context;
mod prompt;
pub(super) mod request;
pub(super) mod turn;
mod vision;

use turn::{Agent, ImageIn, ModelWindow, Request, Vision, emit};
