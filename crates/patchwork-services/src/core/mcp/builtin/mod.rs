pub(crate) mod registry;

use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::core::Error;
use crate::core::mcp::client::{PROTOCOL, TurnTool};
use crate::core::mcp::naming::OWN_SERVER;

pub(crate) use registry::{BuiltinRegistry, is_own_tool};

type ToolHandler =
    Box<dyn Fn(&str, &str, &Value, &dyn Fn() -> bool) -> Result<String, Error> + Send + Sync>;
type ToolLister = Box<dyn Fn(&str) -> Vec<Value> + Send + Sync>;

pub(crate) struct BuiltinHandlers {
    pub tool: ToolHandler,
    pub list_tools: ToolLister,
}

impl std::fmt::Debug for BuiltinHandlers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BuiltinHandlers").finish_non_exhaustive()
    }
}

static HANDLERS: OnceLock<BuiltinHandlers> = OnceLock::new();

pub(crate) fn install(handlers: BuiltinHandlers) {
    let _ = HANDLERS.set(handlers);
}

pub(crate) fn list_own(chat_id: &str) -> Vec<Value> {
    HANDLERS
        .get()
        .map(|h| (h.list_tools)(chat_id))
        .unwrap_or_default()
}

pub(crate) fn own_turn_tools(chat_id: &str) -> Vec<TurnTool> {
    list_own(chat_id)
        .into_iter()
        .filter_map(|tool| {
            let name = tool["name"].as_str()?.to_string();
            if name == crate::core::vault::requests::TOOL {
                return None;
            }
            Some(TurnTool {
                tool: name.clone(),
                name,
                server: OWN_SERVER.into(),
                description: tool["description"].as_str().unwrap_or_default().into(),
                parameters: tool["inputSchema"].clone(),
                read_only: false,
            })
        })
        .collect()
}

pub(crate) fn call_own(
    chat_id: &str,
    tool: &str,
    args: &Value,
    stopped: &dyn Fn() -> bool,
) -> Result<String, Error> {
    HANDLERS
        .get()
        .ok_or_else(|| "Patchwork is still starting".into())
        .and_then(|h| (h.tool)(chat_id, tool, args, stopped))
}

pub(crate) fn handle_request(
    chat_id: &str,
    method: &str,
    params: &Value,
    stopped: &dyn Fn() -> bool,
) -> Result<Value, Error> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": OWN_SERVER, "version": crate::core::system::VERSION},
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": list_own(chat_id)})),
        "tools/call" => {
            let tool = params["name"].as_str().unwrap_or_default();
            let (text, error) = match call_own(chat_id, tool, &params["arguments"], stopped) {
                Ok(text) => (text, false),
                Err(error) => (error.to_string(), true),
            };
            Ok(json!({"content": [{"type": "text", "text": text}], "isError": error}))
        }
        _ => Err(format!("Patchwork's own server does not answer {method}").into()),
    }
}
