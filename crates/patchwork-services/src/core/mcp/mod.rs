pub mod bridge;
pub mod builtin;
pub mod client;
pub mod naming;

#[doc(inline)]
pub use bridge::{
    CLI_PROVIDERS, HEADERS_ARG, LAUNCH_ARG, OWN_SERVER, PROXY_ARG, ProviderMcpCapabilities,
    SessionRelayMode, all_capabilities, app_view_url, cancel_sign_in, capabilities, clis,
    overrides, register, run_headers, run_launch, run_proxy, sign_in, sign_out, verified_app_view,
};
#[doc(inline)]
pub use client::{
    McpServer, PromptInfo, ResourceInfo, ResourceTemplateInfo, SESSION_PROVIDERS, ServerView,
    ToolInfo, TurnTool, all_turn_tools, call, counts, dir, identity, init, list, oauth, probe,
    remove, restart, same_server, save, shared_servers, shutdown, tool_budget, turn_tools,
};
#[doc(inline)]
pub use crate::core::ipc::{own_relay_file, relay_endpoint, relay_file};

pub(crate) use bridge::launched;
pub(crate) use builtin::{call_own, is_own_tool, list_own, own_turn_tools};
pub(crate) use client::{restart_changed, server_names};
