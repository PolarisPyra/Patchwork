//! Claude Code (`claude -p` with stream-json input and output).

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
    auth, auth_status, cli, configured_model, entrypoint, home, home_in, identity, models,
    settings_file, settings_file_in, sign_out,
};
pub(crate) use crate::providers::claude::{credentials, mcp_signed_in};
#[doc(inline)]
pub use input::{
    approval_reply, background_task, interrupt, set_effort, set_model, set_permission_mode,
    steer_message, stop_task, turn_args, user_message,
};
#[doc(inline)]
pub use stream::parse;
#[doc(inline)]
pub use tasks::{SHELL_TASK, subagent_events};
#[doc(inline)]
pub use todos::TaskList;
