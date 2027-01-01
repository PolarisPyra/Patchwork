//! Grok Build (`grok agent stdio`, Agent Client Protocol JSON-RPC over stdio).

mod agent;
mod dispatch;
mod input;
mod replies;
mod server_requests;
mod tools;
mod updates;

pub(crate) use agent::Grok;
pub use dispatch::parse;
pub use input::{
    Wanted, approval_reply, configure, interrupt, prompt_input, turn_args, turn_env, turn_input,
};
pub use updates::CONTEXT_REQUEST;
