//! `session/update` notifications from Grok: text, thoughts, plans, tool calls, and session
//! state.

use serde_json::Value;

use crate::core::chats::{PlanStep, TokenUsage};
use crate::core::events::ChatEvent;
use crate::core::provider::{
    Parsed, ProviderSlashCommand, ToolStart, TurnSpec, file_touched, relative, say_at_start,
    step_status, text_delta, thinking, tool_finished, tool_started,
};

use super::tools;

/// How the request id of a context report starts.
pub const CONTEXT_REQUEST: &str = "acp-context-";

pub(super) fn parse_session_update(
    update: &Value,
    spec: &TurnSpec,
    message_id: &str,
    out: &mut Vec<Parsed>,
) {
    match update["sessionUpdate"].as_str() {
        Some("available_commands_update") => {
            let commands: Vec<ProviderSlashCommand> = update["availableCommands"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|cmd| {
                    let name = cmd["name"].as_str()?.trim();
                    if name.is_empty() || hidden_command(name) {
                        return None;
                    }
                    Some(ProviderSlashCommand {
                        name: name.into(),
                        description: cmd["description"]
                            .as_str()
                            .map(str::trim)
                            .filter(|description| !description.is_empty())
                            .map(String::from),
                    })
                })
                .collect();
            out.push(Parsed::SlashCommands(commands));
        }
        Some("agent_message_chunk") => {
            if update["content"]["type"].as_str() == Some("text")
                && let Some(text) = update["content"]["text"].as_str().filter(|t| !t.is_empty())
            {
                out.push(text_delta(message_id, text));
            }
        }
        Some("agent_thought_chunk") => {
            if update["content"]["type"].as_str() == Some("text")
                && let Some(text) = update["content"]["text"].as_str().filter(|t| !t.is_empty())
            {
                out.push(thinking(message_id, text));
            }
        }
        Some("plan") => {
            let steps: Vec<PlanStep> = update["entries"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let text = entry["content"]
                        .as_str()
                        .or_else(|| entry["step"].as_str())?
                        .trim();
                    if text.is_empty() {
                        return None;
                    }
                    Some(PlanStep {
                        text: text.into(),
                        status: step_status(entry["status"].as_str()),
                    })
                })
                .collect();
            if !steps.is_empty() {
                out.push(Parsed::Event(ChatEvent::PlanUpdated {
                    message_id: message_id.into(),
                    steps,
                }));
            }
        }
        Some("tool_call" | "tool_call_update") => parse_tool_call(update, spec, message_id, out),
        Some("current_mode_update") => {
            if let Some(mode) = update["currentModeId"].as_str().filter(|m| !m.is_empty()) {
                out.push(Parsed::AgentMode(mode.into()));
            }
        }
        Some("config_option_update") => {
            if update["configOptions"].is_array() {
                out.push(Parsed::AgentConfig(update["configOptions"].clone()));
            }
        }
        Some("usage_update") => {
            if let Some(used) = update["used"].as_u64().filter(|&n| n > 0) {
                out.push(Parsed::RequestUsage {
                    request_id: format!("{CONTEXT_REQUEST}{message_id}"),
                    usage: TokenUsage {
                        context: used,
                        context_window: update["size"].as_u64().filter(|&n| n > 0),
                        ..Default::default()
                    },
                    top_level: true,
                    model: None,
                });
            }
        }
        Some("compaction_update") => match update["status"].as_str() {
            Some("in_progress") => out.push(Parsed::Compacting),
            Some("completed") => {
                let summary: Vec<&str> = update["summary"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|block| block["text"].as_str())
                    .filter(|text| !text.trim().is_empty())
                    .collect();
                out.push(Parsed::Compacted(
                    (!summary.is_empty()).then(|| summary.join("\n")),
                ));
            }
            _ => {}
        },
        // Grok's own title, its echoed user message, and anything newer are ignored.
        _ => {}
    }
}

/// One `tool_call` or `tool_call_update`: the call as it starts, changes, or ends.
fn parse_tool_call(update: &Value, spec: &TurnSpec, message_id: &str, out: &mut Vec<Parsed>) {
    let Some(id) = update["toolCallId"].as_str().filter(|id| !id.is_empty()) else {
        return;
    };
    let started = if tools::is_subagent(update) {
        let subagent = tools::subagent_descriptor(update);
        ToolStart {
            id,
            name: "Agent",
            summary: subagent.description.clone(),
            subagent: Some(subagent),
            parent: None,
        }
    } else {
        ToolStart::new(
            id,
            tools::tool_name(update),
            tools::tool_summary(update, spec.root),
        )
    };
    let mut event = tool_started(message_id, started);
    if let Parsed::Event(ChatEvent::ToolStarted { tool, .. }) = &mut event {
        tool.lines = tools::diff_lines(update);
    }
    say_at_start(&mut event, tools::tool_args(update));
    out.push(event);

    let status = update["status"].as_str();
    if matches!(status, Some("completed" | "failed")) {
        let failed = status == Some("failed") || tools::failed(update);
        if !failed && tools::touches_files(update) {
            for path in tools::tool_paths(update) {
                out.push(file_touched(message_id, relative(spec.root, &path)));
            }
        }
        let output = tools::tool_output(update);
        out.push(tool_finished(message_id, id, failed, &output));
    }
}

/// Grok's `x.ai/session_notification` updates: compaction progress, retries waiting out a
/// rate limit, and the rest Patchwork does not need (tool call deltas, subagent bookkeeping,
/// turn summaries). Token usage and context come from the prompt's own result.
pub(super) fn parse_session_notification(
    v: &Value,
    _spec: &TurnSpec,
    _message_id: &str,
    out: &mut Vec<Parsed>,
) {
    let update = &v["params"]["update"];
    match update["sessionUpdate"].as_str() {
        Some("auto_compact_started") => out.push(Parsed::Compacting),
        Some("auto_compact_completed") => {
            let summary = update["summary_preview"]
                .as_str()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(String::from);
            out.push(Parsed::Compacted(summary));
        }
        Some("auto_compact_failed" | "auto_compact_cancelled") => {
            out.push(Parsed::Compacted(None));
        }
        Some("retry_state") if update["type"].as_str() == Some("retrying") => {
            out.push(Parsed::Retrying {
                reason: retry_reason(&update["reason"]),
                attempt: count(update, "attempt"),
                max_attempts: count(update, "maxRetries"),
            });
        }
        Some("auto_recovery_started") => {
            out.push(Parsed::Retrying {
                reason: retry_reason(&update["error"]),
                attempt: count(update, "attempt"),
                max_attempts: count(update, "max_retries"),
            });
        }
        _ => {}
    }
}

fn retry_reason(value: &Value) -> String {
    value
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or("Grok is retrying its request")
        .to_string()
}

fn count(update: &Value, key: &str) -> Option<u32> {
    update[key]
        .as_u64()
        .and_then(|count| u32::try_from(count).ok())
}

/// Commands Patchwork hides from Grok's slash list: ones Grok would run outside Patchwork's
/// permission layer, ones only Grok's own terminal UI can run, and ones that would replace
/// Patchwork's session.
fn hidden_command(name: &str) -> bool {
    matches!(
        name,
        "always-approve"
            | "yolo"
            | "auto-review"
            | "auto"
            | "context"
            | "model"
            | "effort"
            | "usage"
            | "cost"
            | "new"
            | "clear"
            | "quit"
            | "exit"
            | "resume"
            | "sessions"
            | "delete"
            | "logout"
            | "login"
            | "dashboard"
            | "fork"
            | "rename"
            | "rewind"
    )
}
