//! Codex (`codex app-server`, JSON-RPC over stdio).

mod agent;
pub(crate) use agent::Codex;
mod input;
pub(crate) use input::{native_objective, oversized_goal, turn_start};
mod parse;
mod subagents;

#[doc(inline)]
pub use crate::providers::codex::{
    CodexLogin, auth, cli, config_file, configured_model, home, models, rollout_files,
};
#[doc(inline)]
pub use input::{
    approval_reply, compact_args, goal_line, interrupt, steer_input, turn_args, turn_input,
};
use input::{
    BARE_CHAT_REQUEST, bare_chat_request, CHAT_REQUEST, GOAL_CLEAR_REQUEST, GOAL_PRE_CLEAR_REQUEST,
    GOAL_PRE_GET_REQUEST, GOAL_PRE_PAUSE_REQUEST, GOAL_CONTROL_REQUEST,
    GOAL_QUESTION_PAUSE_REQUEST, GOAL_START_REQUEST, INTERRUPT_REQUEST, SKILLS_REQUEST,
    STEER_REQUEST, TURN_REQUEST, begin, chat_params,
};
#[doc(inline)]
pub use parse::parse;
#[doc(inline)]
pub use subagents::{background_task, subagent_events};
