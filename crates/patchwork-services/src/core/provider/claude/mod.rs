//! Claude Code (`claude -p` with stream-json input and output).

// Rust guideline compliant 2026-10-09

mod agent;
pub(crate) use agent::Claude;
mod input;
pub mod launch;
mod requests;
mod stream;
mod tasks;
mod todos;

#[doc(inline)]
pub use crate::providers::claude::{
    auth, cli, configured_model, entrypoint, home, models, settings_file,
};
pub(crate) use crate::providers::claude::{credentials, mcp_signed_in, refresh_sign_in};
#[doc(inline)]
pub use input::{
    approval_reply, background_task, interrupt, set_permission_mode, steer_message, stop_task,
    turn_args, user_message,
};
#[doc(inline)]
pub use stream::parse;
#[doc(inline)]
pub use tasks::{SHELL_TASK, subagent_events};
#[doc(inline)]
pub use todos::TaskList;
