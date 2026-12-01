//! MCP servers for API providers.
//!
//! Each server is a file in `mcp/` in the config folder, named after it, holding the entry other
//! MCP clients list under `mcpServers`, so a server's README snippet pastes in as is. Each enabled
//! server starts once, when Patchwork opens, and stays up: every API turn gets its tools without
//! waiting, and a server keeps its state (a browser, a login) between turns. A server runs as a
//! command speaking JSON-RPC over stdio, or at a URL over MCP's streamable HTTP. Environment and
//! header values go to the system credential store, as API keys do, and the file keeps only their
//! names; a value typed into the file by hand is used as is until the server is next saved.

// Rust guideline compliant 2026-11-29

pub mod clis;
pub mod overrides;
mod export;
mod launch;
mod plugins;
mod signin;
pub mod oauth;
mod config;
mod pool;
mod stdio;
mod http;
mod relay;

#[doc(inline)]
pub use config::{
    McpServer, ServerView, ToolInfo, TurnTool, init, dir, list, save, remove, restart,
    shared_servers, identity, same_server, counts,
};
use config::{
    CALL_TIMEOUT, MAX_NAME, MAX_TOOLS, POLL, PROTOCOL, REQUEST_TIMEOUT, RETRY_AFTER, START_TIMEOUT,
    STDERR_TAIL, read_config, resolved,
};
pub(crate) use config::restart_changed;
#[doc(inline)]
pub use pool::{tool_budget, turn_tools, probe, call};
use pool::{pool, live_servers, Notices, announce, Answer, Waiters};
use stdio::StdioServer;
use http::HttpServer;
#[doc(inline)]
pub use export::register;
#[doc(inline)]
pub use signin::{cancel_sign_in, sign_in, sign_out};
#[doc(inline)]
pub use launch::{HEADERS_ARG, LAUNCH_ARG, run_headers, run_launch};
pub(crate) use launch::launched;
#[doc(inline)]
pub use relay::{OWN_SERVER, PROXY_ARG, own_relay_file, relay_endpoint, relay_file, run_proxy};
pub(crate) use launch::relay_path;
pub(crate) use relay::{Handlers, call_own, install, own_turn_tools};
use relay::serve_relay;
