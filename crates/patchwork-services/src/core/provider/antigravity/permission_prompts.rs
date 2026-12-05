//! Requests agy sends Patchwork: permission prompts and questions, mapped to approvals.

// Rust guideline compliant 2026-11-23

use std::path::Path;

use serde_json::{Value, json};

use crate::core::permissions::{PermissionKind, Target};
use crate::core::provider::{Parsed, TurnSpec, one_line, relative};

use super::edits::edit_lines;
use super::questions::question;
use super::tool_fields::{arg_str, tool_args, tool_paths, tool_summary};

pub(super) fn handle_server_request(v: &Value, spec: &TurnSpec) -> Parsed {
    // Qwen Code asks for prompts queued during its reply, which Patchwork sends as steers, and
    // whether it may start a turn of its own.
    let answer = match v["method"].as_str() {
        Some("craft/drainMidTurnQueue") => Some(json!({"messages": [], "hasQueuedPrompt": false})),
        Some("_qwencode/start_turn") => Some(json!({"accepted": true})),
        _ => None,
    };
    if let Some(result) = answer {
        return Parsed::Send(
            json!({"jsonrpc": "2.0", "id": v["id"], "result": result}).to_string(),
        );
    }
    if v["method"].as_str() != Some("session/request_permission") {
        return Parsed::Send(
            json!({
                "jsonrpc": "2.0",
                "id": v["id"],
                "error": {"code": -32601, "message": "Method not supported by Patchwork"},
            })
            .to_string(),
        );
    }

    if let Some(question) = question(v) {
        return question;
    }

    let params = &v["params"];
    let tool = &params["toolCall"];
    let options = params["options"].as_array().map_or(&[][..], Vec::as_slice);

    // Patchwork asks about each call, so a one-off answer is preferred; a lasting one only
    // when agy offers nothing else.
    let kind = |kind: &str| {
        options
            .iter()
            .find(move |o| o["kind"].as_str() == Some(kind))
    };
    let allow_option = kind("allow_once")
        .or_else(|| kind("allow_always"))
        .or_else(|| {
            options
                .iter()
                .find(|o| o["optionId"].as_str() == Some("allow"))
        })
        .and_then(|o| o["optionId"].as_str());
    let deny_option = kind("reject_once")
        .or_else(|| kind("reject_always"))
        .or_else(|| {
            options
                .iter()
                .find(|o| o["optionId"].as_str() == Some("deny"))
        })
        .and_then(|o| o["optionId"].as_str());

    let (title, detail, target) = permission_call(tool, spec.root);
    Parsed::Approval {
        title,
        detail: one_line(&detail),
        reply: json!({
            "id": v["id"],
            "allow_option": allow_option,
            "deny_option": deny_option,
        }),
        questions: Vec::new(),
        target,
    }
}

/// Maps an ACP `session/request_permission` tool call to a Patchwork approval title, detail, and
/// permission rule target.
fn permission_call(tool: &Value, root: &str) -> (String, String, Option<Target>) {
    let name = tool["name"]
        .as_str()
        .or_else(|| tool["_meta"]["toolName"].as_str())
        .unwrap_or_default();
    let kind = tool["kind"].as_str().unwrap_or_default();
    let args = tool_args(tool);

    if kind == "execute" || matches!(name, "run_command" | "execute_command" | "shell") {
        let command = arg_str(args, &["CommandLine", "command_line", "command", "cmd"])
            .or_else(|| tool["title"].as_str())
            .unwrap_or_default();
        let target = (!command.is_empty())
            .then(|| Target::new(PermissionKind::Command, [command.to_string()]));
        return ("Run command".into(), command.into(), target);
    }

    if kind == "edit"
        || matches!(
            name,
            "write_file"
                | "write_to_file"
                | "edit_file"
                | "replace_file_content"
                | "multi_replace_file_content"
                | "create_file"
                | "delete_file"
        )
    {
        let paths = tool_paths(tool, args);
        let detail = if paths.is_empty() {
            tool["title"]
                .as_str()
                .unwrap_or("Edit workspace files")
                .to_string()
        } else {
            paths
                .iter()
                .map(|p| relative(root, p))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let detail = match edit_lines(tool) {
            Some(lines) => format!("{detail} (+{} −{})", lines.added, lines.removed),
            None => detail,
        };
        let target = (!paths.is_empty()).then(|| Target::new(PermissionKind::Edit, paths));
        return ("Edit files".into(), detail, target);
    }

    if kind == "read"
        || matches!(
            name,
            "read_file" | "view_file" | "list_dir" | "grep_search" | "find_by_name"
        )
    {
        let paths = tool_paths(tool, args);
        if let Some(first) = paths.first() {
            let folder = if name.contains("file") {
                Path::new(first)
                    .parent()
                    .map_or_else(|| first.clone(), |p| p.to_string_lossy().into_owned())
            } else {
                first.clone()
            };
            return (
                "Read outside the project".into(),
                relative(root, first),
                Some(Target::new(PermissionKind::Folder, [folder])),
            );
        }
    }

    if (kind == "fetch"
        || matches!(
            name,
            "read_url" | "read_url_content" | "execute_url" | "fetch_url"
        ))
        && let Some(url) = arg_str(args, &["Url", "url", "URL"])
    {
        return (
            "Fetch a web page".into(),
            url.into(),
            Some(Target::new(PermissionKind::Web, [url.to_string()])),
        );
    }

    if let Some((server, tool_name)) = mcp_tool(tool, name, args) {
        return (
            format!("Use {tool_name} from {server}"),
            one_line(&args.to_string()),
            Some(Target::new(
                PermissionKind::Mcp,
                [format!("{server}/{tool_name}")],
            )),
        );
    }

    let title = if name.is_empty() {
        "Allow action".into()
    } else {
        format!("Run {name}")
    };
    let detail = tool_summary(tool, args, root);
    (title, detail, None)
}

fn mcp_tool(tool: &Value, name: &str, args: &Value) -> Option<(String, String)> {
    if let Some((server, tool_name)) = crate::core::mcp::naming::parse_cli_tool(name, args) {
        return Some((server.to_string(), tool_name.to_string()));
    }
    if tool["_meta"]["is_mcp_tool_call"] == true
        && let Some(server) = ["serverName", "mcpServer", "server"]
            .iter()
            .find_map(|key| tool["_meta"][*key].as_str())
            .filter(|s| !s.is_empty())
        && !name.is_empty()
    {
        let stripped = name
            .strip_prefix(&format!("mcp__{server}__"))
            .or_else(|| name.strip_prefix(&format!("mcp_{server}_")))
            .unwrap_or(name);
        if !stripped.is_empty() {
            return Some((server.to_string(), stripped.to_string()));
        }
    }
    if name.is_empty()
        && let Some(title) = tool["title"].as_str()
    {
        let candidate = title
            .trim()
            .strip_prefix("Running ")
            .or_else(|| title.trim().strip_prefix("Run "))
            .or_else(|| title.trim().strip_prefix("Use "))
            .unwrap_or(title.trim())
            .trim_end_matches('?');
        if let Some(pair) = parse_mcp_name(candidate) {
            return Some(pair);
        }
    }
    None
}

fn parse_mcp_name(name: &str) -> Option<(String, String)> {
    crate::core::mcp::naming::parse_cli_name(name)
        .map(|(server, tool)| (server.into(), tool.into()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::core::chats::AccessMode;
    use crate::core::permissions::{PermissionKind, Target};
    use crate::core::provider::{AgentKind, Parsed, TurnSpec, parse_line};

    use super::permission_call;

    #[test]
    fn recognizes_antigravity_patchwork_mcp_formats() {
        let (_, _, target) = permission_call(
            &json!({"name": "mcp_patchwork_list_chats", "rawInput": {}}),
            "/repo",
        );
        assert_eq!(
            target,
            Some(Target::new(PermissionKind::Mcp, ["patchwork/list_chats"]))
        );

        let (_, _, target) = permission_call(
            &json!({"_meta": {"toolName": "mcp_patchwork_quilt"}, "rawInput": {}}),
            "/repo",
        );
        assert_eq!(
            target,
            Some(Target::new(PermissionKind::Mcp, ["patchwork/quilt"]))
        );

        let (_, _, target) = permission_call(
            &json!({
                "name": "call_mcp_tool",
                "rawInput": {"ServerName": "patchwork", "ToolName": "board_list", "Arguments": {}}
            }),
            "/repo",
        );
        assert_eq!(
            target,
            Some(Target::new(PermissionKind::Mcp, ["patchwork/board_list"]))
        );

        let (_, _, target) = permission_call(
            &json!({"name": "mcp__patchwork__read_chat", "rawInput": {}}),
            "/repo",
        );
        assert_eq!(
            target,
            Some(Target::new(PermissionKind::Mcp, ["patchwork/read_chat"]))
        );
    }

    #[test]
    fn supervised_parse_checks_patchwork_mcp_and_asks_third_party() {
        let spec = TurnSpec {
            agent: AgentKind::Antigravity,
            mode: AccessMode::Supervised,
            root: "/repo",
            chat_id: "chat-1",
            text: "",
            native_goal_objective: None,
            native_goal_paused: None,
            native_goal_question_resume: None,
            attachments: &[],
            images: &[],
            session_id: None,
            model: None,
            effort: None,
            vision_model: None,
            compact_window: 0,
            unlimited_steps: false,
            token_limit: 0,
            dispatcher: false,
            host: None,
            skills_dir: None,
            instructions: None,
            agents: &[],
            hooks: &[],
            guarded: &[],
        };
        let own_req = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "session/request_permission",
            "params": {
                "toolCall": {"name": "mcp_patchwork_list_chats", "rawInput": {}},
                "options": [{"optionId": "allow_once", "kind": "allow_once"}]
            }
        });
        let parsed = parse_line(AgentKind::Antigravity, &own_req, &spec, "m1");
        assert!(matches!(parsed.as_slice(), [Parsed::Check { .. }]));

        let other_req = json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "session/request_permission",
            "params": {
                "toolCall": {"name": "mcp__github__create_issue", "rawInput": {}},
                "options": [{"optionId": "allow_once", "kind": "allow_once"}]
            }
        });
        let parsed = parse_line(AgentKind::Antigravity, &other_req, &spec, "m1");
        assert!(matches!(parsed.as_slice(), [Parsed::Approval { .. }]));
    }
}
