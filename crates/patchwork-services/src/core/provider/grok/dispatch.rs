//! Routes each JSON-RPC line from `grok agent stdio` by kind, and turns Grok's background task
//! and compaction notifications into Patchwork events.

use serde_json::Value;

use crate::core::chats::{BackgroundTask, TaskStatus, ToolCall, tool_output};
use crate::core::provider::{Parsed, TaskEvent, TurnSpec};
use crate::core::system::now_ms;

use super::replies::handle_response;
use super::server_requests::handle_server_request;
use super::updates::{parse_session_notification, parse_session_update};

/// Maps one JSON-RPC line from `grok agent stdio` into Patchwork events, approvals, or
/// follow-up writes.
#[must_use]
pub fn parse(v: &Value, spec: &TurnSpec, message_id: &str) -> Vec<Parsed> {
    let mut out = Vec::new();
    match (v.get("id").filter(|id| !id.is_null()), v["method"].as_str()) {
        // Response to one of Patchwork's requests.
        (Some(id), None) => handle_response(id, v, spec, message_id, &mut out),
        // Server-initiated request, such as `session/request_permission` or a question.
        (Some(_), Some(_)) => out.push(handle_server_request(v, spec)),
        // Server notification.
        (None, Some(method)) => {
            let name = method.strip_prefix('_').unwrap_or(method);
            match name {
                "session/update" => {
                    parse_session_update(&v["params"]["update"], spec, message_id, &mut out);
                }
                "x.ai/session_notification" => {
                    parse_session_notification(v, spec, message_id, &mut out);
                }
                "x.ai/task_backgrounded" => {
                    if let Some(event) = task_backgrounded(&v["params"]) {
                        out.push(Parsed::Task(event));
                    }
                }
                "x.ai/task_completed" => {
                    if let Some(event) = task_completed(&v["params"]) {
                        out.push(Parsed::Task(event));
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
    out
}

/// A command Grok moved to the background.
fn task_backgrounded(params: &Value) -> Option<TaskEvent> {
    let update = &params["update"];
    let task_id = update["task_id"].as_str().filter(|id| !id.is_empty())?;
    let command = update["command"].as_str().unwrap_or_default().to_string();
    let description = update["description"]
        .as_str()
        .or_else(|| update["monitor_description"].as_str())
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map_or_else(|| command.clone(), String::from);
    let output_file = update["output_file"]
        .as_str()
        .filter(|path| !path.is_empty())
        .map(String::from);
    let tool_id = update["tool_call_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map_or_else(|| task_id.to_string(), String::from);
    Some(TaskEvent::Started {
        task: BackgroundTask {
            tool_id,
            task_id: Some(task_id.to_string()),
            run_id: None,
            kind: "command".into(),
            description,
            status: TaskStatus::Running,
            started_at: now_ms(),
            summary: None,
            output: output_file,
            cut_off: false,
        },
        task_id: task_id.to_string(),
        top_level: true,
        backgrounded: true,
    })
}

/// A background task Grok reported as finished.
fn task_completed(params: &Value) -> Option<TaskEvent> {
    let snapshot = &params["update"]["task_snapshot"];
    let task_id = snapshot["task_id"].as_str().filter(|id| !id.is_empty())?;
    let exit_code = snapshot["exit_code"].as_i64();
    let signal = snapshot["signal"]
        .as_str()
        .filter(|signal| !signal.is_empty());
    let success = exit_code == Some(0) || (exit_code.is_none() && signal.is_none());
    let output = snapshot["output"].as_str().unwrap_or_default();
    Some(TaskEvent::Ended {
        task_id: task_id.to_string(),
        status: if success {
            TaskStatus::Done
        } else {
            TaskStatus::Failed
        },
        summary: None,
        output: tool_output(output),
    })
}

/// The background task a tool call still running when its reply ends is listed as.
#[must_use]
pub fn background_task(tool: &ToolCall) -> Option<BackgroundTask> {
    if tool.parent.is_some() {
        return None;
    }
    let kind = if tool.subagent.is_some() || tool.name == "Agent" {
        "agent"
    } else if matches!(
        tool.name.as_str(),
        "run_terminal_command" | "run_terminal_cmd" | "shell" | "execute"
    ) {
        "command"
    } else {
        return None;
    };
    Some(BackgroundTask {
        tool_id: tool.id.clone(),
        task_id: None,
        run_id: None,
        kind: kind.into(),
        description: tool.summary.clone(),
        status: TaskStatus::Running,
        started_at: tool.started_at.unwrap_or_else(now_ms),
        summary: None,
        output: None,
        cut_off: false,
    })
}
