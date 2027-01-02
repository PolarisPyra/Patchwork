//! Session-level MCP overrides that hand each provider CLI Patchwork's own server and any
//! enabled Patchwork servers without overwriting a provider's own distinct native servers.

use std::collections::BTreeMap;

use serde_json::Value;

use super::clis::effective_servers;
use crate::core::mcp::{self, naming};
use crate::core::provider::AgentKind;

/// How long an agent waits on one of Patchwork's own tools, which may wait an hour for the user.
const OWN_TIMEOUT_SECS: u64 = 65 * 60;

/// The command and arguments that reach Patchwork's own server for the agent of `chat_id`.
pub fn own_server(chat_id: &str) -> Option<(String, Vec<String>)> {
    let relay = mcp::own_relay_file()?;
    let exe = crate::core::provider::hooks::own_program()?;
    let args = [
        mcp::PROXY_ARG,
        &relay.display().to_string(),
        mcp::OWN_SERVER,
        chat_id,
    ];
    Some((exe.display().to_string(), args.map(String::from).into()))
}

/// Whether Patchwork should relay `name` to `agent` in workspace `root`: skips when `agent`
/// already defines a distinct active native server under `name` so provider-specific config
/// takes deterministic precedence without accidental clobbering.
fn should_relay_for_session(agent: AgentKind, root: &str, name: &str) -> bool {
    let native = effective_servers(agent, root);
    let Some(existing) = native.get(name) else {
        return true;
    };
    if existing.server.disabled {
        return true;
    }
    if mcp::launched(&existing.server) == Some(name) {
        return true;
    }
    let shared = mcp::shared_servers();
    shared
        .iter()
        .any(|(ours, cfg)| ours == name && mcp::same_server(&existing.server, cfg))
}

/// OpenCode's config for Patchwork's own server and opted-in Patchwork MCP servers, for `chat_id`.
#[must_use]
pub fn opencode_config(root: &str, chat_id: &str) -> Option<Value> {
    let (exe, args) = own_server(chat_id)?;
    let mut servers = serde_json::Map::new();
    let mut add = |name: String, args: Vec<String>, timeout: u64| {
        let command: Vec<_> = std::iter::once(exe.clone()).chain(args).collect();
        servers.insert(
            name,
            serde_json::json!({
                "type": "local",
                "command": command,
                "enabled": true,
                "timeout": timeout * 1000,
            }),
        );
    };
    add(mcp::OWN_SERVER.into(), args, OWN_TIMEOUT_SECS);
    if let Some(relay) = mcp::own_relay_file() {
        let relay = relay.display().to_string();
        let configured = mcp::client::read_config().mcp_servers;
        for name in mcp::client::relay_server_names(AgentKind::OpenCode) {
            if should_relay_for_session(AgentKind::OpenCode, root, &name) {
                let timeout = configured
                    .get(&name)
                    .map_or(mcp::client::CALL_TIMEOUT.as_secs(), |s| {
                        s.call_timeout().as_secs()
                    });
                add(
                    name.clone(),
                    vec![mcp::PROXY_ARG.into(), relay.clone(), name],
                    timeout,
                );
            }
        }
    }
    Some(serde_json::json!({"mcp": servers}))
}

/// Patchwork's own server and enabled Patchwork MCP servers as an ACP `mcpServers` list,
/// for `agent` in workspace `root` and `chat_id`. Empty when Patchwork's relay cannot be reached.
#[must_use]
pub fn acp_servers(agent: AgentKind, root: &str, chat_id: &str) -> Value {
    let Some((exe, args)) = own_server(chat_id) else {
        return Value::Array(Vec::new());
    };
    let mut servers = vec![serde_json::json!({
        "name": mcp::OWN_SERVER,
        "command": exe,
        "args": args,
        "env": [],
    })];
    if let Some(relay) = mcp::own_relay_file() {
        let relay = relay.display().to_string();
        for name in crate::core::mcp::client::relay_server_names(agent) {
            if should_relay_for_session(agent, root, &name) {
                servers.push(serde_json::json!({
                    "name": name,
                    "command": exe,
                    "args": [mcp::PROXY_ARG, relay, name],
                    "env": [],
                }));
            }
        }
    }
    Value::Array(servers)
}

/// Builds the arguments that give a CLI turn Patchwork's MCP server and redirect shared servers
/// to Patchwork's running copy so the CLI does not spawn duplicate server processes.
#[must_use]
pub fn overrides(agent: AgentKind, root: &str, chat_id: &str) -> Vec<String> {
    let Some((exe, own)) = own_server(chat_id) else {
        return Vec::new();
    };
    let mut relays = shared_relays(agent, root);
    relays.insert(mcp::OWN_SERVER.to_string(), (own, Some(OWN_TIMEOUT_SECS)));
    match agent {
        AgentKind::Claude => {
            let servers: serde_json::Map<String, Value> = relays
                .into_iter()
                .map(|(name, (args, timeout))| {
                    let mut entry = serde_json::json!({"command": exe, "args": args});
                    if let Some(secs) = timeout {
                        entry["timeout"] = (secs * 1000).into();
                    }
                    (name, entry)
                })
                .collect();
            vec![
                "--mcp-config".into(),
                serde_json::json!({"mcpServers": servers}).to_string(),
                "--allowedTools".into(),
                claude_own_allowed_tools(chat_id),
            ]
        }
        AgentKind::Codex => relays
            .into_iter()
            // `-c` splits its key on dots, so a name must not hold one.
            .filter(|(name, _)| {
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            })
            .flat_map(|(name, (args, timeout))| {
                let command_val = toml::Value::String(exe.clone());
                let args_val =
                    toml::Value::Array(args.iter().cloned().map(toml::Value::String).collect());
                let mut config = vec![
                    "-c".to_string(),
                    format!("mcp_servers.{name}.command={command_val}"),
                    "-c".to_string(),
                    format!("mcp_servers.{name}.args={args_val}"),
                ];
                if let Some(secs) = timeout {
                    config.extend([
                        "-c".to_string(),
                        format!("mcp_servers.{name}.tool_timeout_sec={secs}"),
                    ]);
                }
                if name == mcp::OWN_SERVER {
                    let direct_namespaces =
                        toml::Value::Array(vec![toml::Value::String(naming::claude_server(&name))]);
                    config.extend([
                        "-c".to_string(),
                        format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""),
                        "-c".to_string(),
                        format!(
                            "features.code_mode.direct_only_tool_namespaces={direct_namespaces}"
                        ),
                    ]);
                }
                config
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Builds the arguments that give a dispatcher's Claude turn Patchwork's server and no other.
#[must_use]
pub fn dispatcher_overrides(chat_id: &str) -> Vec<String> {
    let Some((exe, args)) = own_server(chat_id) else {
        return Vec::new();
    };
    let server = serde_json::json!({
        "command": exe, "args": args, "timeout": OWN_TIMEOUT_SECS * 1000,
    });
    vec![
        "--mcp-config".into(),
        serde_json::json!({"mcpServers": {mcp::OWN_SERVER: server}}).to_string(),
        "--strict-mcp-config".into(),
        "--allowedTools".into(),
        claude_own_allowed_tools(chat_id),
    ]
}

fn claude_own_allowed_tools(chat_id: &str) -> String {
    let mut allowed = vec![
        naming::claude_server_wildcard(mcp::OWN_SERVER),
        naming::claude_server(mcp::OWN_SERVER),
    ];
    for tool in mcp::own_turn_tools(chat_id)
        .into_iter()
        .map(|tool| tool.tool)
        .chain([
            crate::core::vault::requests::TOOL.to_string(),
            crate::core::chats::delegate::TOOL.to_string(),
        ])
    {
        let name = naming::claude_tool(mcp::OWN_SERVER, &tool);
        if !allowed.contains(&name) {
            allowed.push(name);
        }
    }
    allowed.join(",")
}

/// The relay arguments and optional custom timeout (seconds) for each server the CLI shares with
/// Patchwork, keyed by the CLI's name for it.
fn shared_relays(agent: AgentKind, root: &str) -> BTreeMap<String, (Vec<String>, Option<u64>)> {
    if super::providers::capabilities(agent).session_relay
        != super::providers::SessionRelayMode::CliFlags
    {
        return BTreeMap::new();
    }
    let Some(relay) = mcp::own_relay_file() else {
        return BTreeMap::new();
    };
    let shared = mcp::shared_servers();
    if shared.is_empty() {
        return BTreeMap::new();
    }
    effective_servers(agent, root)
        .into_values()
        .filter(|f| !f.server.disabled)
        .filter_map(|f| {
            let launched = mcp::launched(&f.server);
            let (ours, server) = shared.iter().find(|(name, s)| match launched {
                Some(launched) => launched == name,
                None => mcp::same_server(&f.server, s),
            })?;
            let args = vec![
                mcp::PROXY_ARG.to_string(),
                relay.display().to_string(),
                ours.clone(),
            ];
            let timeout = server.timeout_secs.filter(|s| (1..=3600).contains(s));
            Some((f.name, (args, timeout)))
        })
        .collect()
}
