mod config;
mod http;
mod import;
pub use import::parse_servers;
pub mod oauth;
mod pool;
mod stdio;

#[doc(inline)]
pub use config::{
    McpServer, PromptInfo, ResourceInfo, ResourceTemplateInfo, SESSION_PROVIDERS, ServerView,
    ToolInfo, TurnTool, counts, dir, identity, init, list, remove, restart, same_server, save,
    shared_servers,
};
pub(crate) use config::{
    CALL_TIMEOUT, PROTOCOL, REQUEST_TIMEOUT, read_config, relay_server_names, resolved,
    restart_changed, server_names, set_dir,
};
use config::{MAX_NAME, MAX_TOOLS, POLL, RETRY_AFTER, START_TIMEOUT};
use http::HttpServer;
#[doc(inline)]
pub use pool::{all_turn_tools, call, probe, shutdown, tool_budget, turn_tools};
pub(crate) use pool::{
    Conn, RpcError, ensure_entry, next_listener_id, normalize_schema, notices_for, pool,
    release_subscriptions,
};
use pool::{Answer, ConnState, Notices, Waiters, announce, live_servers};
use stdio::StdioServer;
