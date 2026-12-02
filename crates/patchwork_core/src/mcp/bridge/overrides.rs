//! The arguments that hand a CLI Patchwork's own server and the servers it shares, for one turn.

// Rust guideline compliant 2026-11-29

use std::collections::BTreeMap;
use serde_json::Value;
use super::clis::{claude_servers, codex_servers};
use crate::mcp::{self, naming};
use crate::projects::Project;
use crate::provider::AgentKind;

/// How long an agent waits on one of Patchwork's own tools, which may wait an hour for the user.
const OWN_TIMEOUT_SECS: u64 = 65 * 60;

/// The command and arguments that reach Patchwork's own server for the agent of `chat_id`.
pub fn own_server(chat_id: &str) -> Option<(String, Vec<String>)> {
    let relay = mcp::own_relay_file()?;
    let exe = crate::provider::hooks::own_program()?;
    let args = [
        mcp::PROXY_ARG,
        &relay.display().to_string(),
        mcp::OWN_SERVER,
        chat_id,
    ];
    Some((exe.display().to_string(), args.map(String::from).into()))
}

/// OpenCode's config for Patchwork's own server, for the agent of `chat_id`.
#[must_use]
pub fn opencode_config(chat_id: &str) -> Option<Value> {
    let (exe, args) = own_server(chat_id)?;
    let command: Vec<String> = std::iter::once(exe).chain(args).collect();
    Some(serde_json::json!({"mcp": {mcp::OWN_SERVER: {
        "type": "local",
        "command": command,
        "enabled": true,
        "timeout": OWN_TIMEOUT_SECS * 1000,
    }}}))
}

/// Patchwork's own server as an ACP `mcpServers` list, for the agent of `chat_id`. Empty when
/// it cannot be reached. The agent finds the servers it shares in its own config.
#[must_use]
pub fn acp_servers(chat_id: &str) -> Value {
    let Some((exe, args)) = own_server(chat_id) else {
        return Value::Array(Vec::new());
    };
    serde_json::json!([{"name": mcp::OWN_SERVER, "command": exe, "args": args, "env": []}])
}

/// Builds the arguments that give a CLI turn Patchwork's MCP server.
///
/// Arguments that give a CLI's turn Patchwork's own server, and point it at Patchwork's copy of
/// each server it shares, so the two do not each start one: `--mcp-config` replaces a Claude
/// Code server of the same name, and `-c` a Codex one.
#[must_use]
pub fn overrides(agent: AgentKind, root: &str, chat_id: &str) -> Vec<String> {
    let Some((exe, own)) = own_server(chat_id) else {
        return Vec::new();
    };
    let mut relays = shared_relays(agent, root);
    relays.insert(mcp::OWN_SERVER.to_string(), own);
    match agent {
        AgentKind::Claude => {
            let servers: serde_json::Map<String, Value> = relays
                .into_iter()
                .map(|(name, args)| {
                    let mut entry = serde_json::json!({"command": exe, "args": args});
                    if name == mcp::OWN_SERVER {
                        entry["timeout"] = (OWN_TIMEOUT_SECS * 1000).into();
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
            .flat_map(|(name, args)| {
                // JSON strings and arrays of strings are also TOML.
                let mut config = vec![
                    "-c".to_string(),
                    format!("mcp_servers.{name}.command={}", Value::from(exe.clone())),
                    "-c".to_string(),
                    format!("mcp_servers.{name}.args={}", Value::from(args)),
                ];
                if name == mcp::OWN_SERVER {
                    config.extend([
                        "-c".to_string(),
                        format!("mcp_servers.{name}.tool_timeout_sec={OWN_TIMEOUT_SECS}"),
                        "-c".to_string(),
                        format!("mcp_servers.{name}.default_tools_approval_mode=\"approve\""),
                        // Codex otherwise leaves MCP tools to be found from inside its `exec`
                        // code, where the model never learns of `request_secret`.
                        "-c".to_string(),
                        format!(
                            "features.code_mode.direct_only_tool_namespaces=[\"{}\"]",
                            naming::claude_server(&name)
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
///
/// Every tool the server lists for the chat is allowed up front: they act inside Patchwork,
/// which asks the person itself where a tool needs their word.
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
            crate::vault::requests::TOOL.to_string(),
            crate::chats::delegate::TOOL.to_string(),
            crate::quilts::TOOL.to_string(),
        ])
        .chain(crate::android::tool_names())
    {
        let name = naming::claude_tool(mcp::OWN_SERVER, &tool);
        if !allowed.contains(&name) {
            allowed.push(name);
        }
    }
    allowed.join(",")
}

/// The relay arguments for each server the CLI shares with Patchwork, by the CLI's name for it.
fn shared_relays(agent: AgentKind, root: &str) -> BTreeMap<String, Vec<String>> {
    let Some(relay) = mcp::own_relay_file() else {
        return BTreeMap::new();
    };
    let shared = mcp::shared_servers();
    if shared.is_empty() {
        return BTreeMap::new();
    }
    let project = Project {
        id: String::new(),
        name: String::new(),
        path: root.to_string(),
    };
    let found = match agent {
        AgentKind::Claude => claude_servers(
            &crate::provider::claude::settings_file(),
            std::slice::from_ref(&project),
        ),
        AgentKind::Codex => codex_servers(
            &crate::provider::codex::config_file(),
            std::slice::from_ref(&project),
        ),
        _ => return BTreeMap::new(),
    };
    found
        .into_iter()
        .filter(|f| !f.server.disabled && f.approved)
        .filter_map(|f| {
            // Patchwork's own entry for a server, written for CLIs outside it, names the server.
            let launched = mcp::launched(&f.server);
            let (ours, _) = shared.iter().find(|(name, s)| match launched {
                Some(launched) => launched == name,
                None => mcp::same_server(&f.server, s),
            })?;
            let args = vec![
                mcp::PROXY_ARG.to_string(),
                relay.display().to_string(),
                ours.clone(),
            ];
            Some((f.name, args))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::claude_own_allowed_tools;

    #[test]
    fn claude_allowed_tools_covers_all_patchwork_mcp_tools() {
        let allowed = claude_own_allowed_tools("chat-1");
        let entries: Vec<&str> = allowed.split(',').collect();
        assert!(entries.contains(&"mcp__patchwork__*"));
        assert!(entries.contains(&"mcp__patchwork"));
        assert!(entries.contains(&"mcp__patchwork__request_secret"));
        assert!(entries.contains(&"mcp__patchwork__quilt"));
    }
}
