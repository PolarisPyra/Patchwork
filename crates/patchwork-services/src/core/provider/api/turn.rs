//! Starting a turn in Patchwork's own harness, and reading the lines it writes.

// Rust guideline compliant 2026-10-09

use crate::core::Error;
use std::collections::HashMap;

use serde_json::{Value, json};

use crate::core::events::ChatEvent;
use crate::core::provider::{AgentKind, AgentStatus, ProviderSlashCommand};
use crate::core::chats::{PlanStep, Question, QuestionOption, TokenUsage};
use crate::core::permissions::Target;
use crate::core::provider::{Image, Parsed, ToolStart, TurnSpec};
use crate::core::mcp;
use crate::core::provider::{file_touched, prompt, text_delta, thinking, tool_finished, tool_started};

pub fn auth(status: &mut AgentStatus) {
    let providers = crate::core::provider::api::providers();
    let enabled = providers.iter().filter(|p| p.enabled).count();
    status.installed = enabled > 0;
    status.signed_in = status.installed;
    status.detail = match enabled {
        0 if providers.is_empty() => "Add a provider in Settings → API Providers".into(),
        0 => "Every API provider is turned off".into(),
        1 => "1 provider".into(),
        n => format!("{n} providers"),
    };
}

#[must_use]
pub fn turn_args() -> Vec<String> {
    vec![crate::core::harness::BRIDGE_ARG.into()]
}

/// The first stdin line: the connection, the conversation's session, and the message. A turn
/// that cannot run, such as one whose provider is gone, gets a line the agent reports as is.
pub fn bridge_request(spec: &TurnSpec) -> String {
    // With a vision model set, it describes the images the user sends and the model works from
    // the description, so the model is sent no images unless it is the vision model.
    let model = spec
        .model
        .map(String::from)
        .or_else(crate::core::provider::api::default_model);
    let vision = spec.vision_model.and_then(|vision| match vision.agent {
        AgentKind::Api if model.as_deref() == Some(vision.model.as_str()) => None,
        AgentKind::Api => crate::core::provider::api::connection(Some(&vision.model)).ok(),
        // Antigravity's terms prohibit repurposing it as an inference backend for an external loop.
        AgentKind::Antigravity => None,
        // The agent runs the CLI itself, as the one the user located when they did.
        agent => Some(json!({
            "agent": agent,
            "model": vision.model,
            "path": crate::core::provider::locate::located(agent),
        })),
    });
    let images_ok = vision.is_none();
    let mut request = match crate::core::provider::api::connection(model.as_deref()) {
        Ok(connection) => connection,
        Err(message) => return json!({"error": message}).to_string(),
    };
    let images: Vec<Value> = spec
        .images
        .iter()
        .map(|i| json!({"mediaType": i.media_type, "data": i.data}))
        .collect();
    // A dispatcher has Patchwork's chat tools only, and no other server's.
    let mut tools = if spec.dispatcher {
        Vec::new()
    } else {
        mcp::turn_tools()
    };
    tools.extend(mcp::own_turn_tools(spec.chat_id));
    let command =
        (spec.attachments.is_empty() && spec.text.trim() == "/compact").then_some("compact");
    let fields = json!({
        "root": spec.root,
        "sessionsDir": crate::core::provider::api::sessions_dir(),
        "sessionId": spec.session_id,
        "text": prompt(spec),
        "images": images,
        "imagesOk": images_ok,
        "vision": vision,
        "mode": spec.mode,
        "effort": spec.effort,
        "compactWindow": spec.compact_window,
        "unlimitedSteps": spec.unlimited_steps,
        "tokenLimit": spec.token_limit,
        "computerUse": !spec.dispatcher && crate::core::computer::enabled(),
        "seeScreen": !spec.dispatcher && crate::core::computer::seeing(),
        "dispatcher": spec.dispatcher,
        "instructions": spec.instructions,
        "command": command,
        "mcpTools": tools,
        "hooks": spec
            .hooks
            .iter()
            .filter(|hook| crate::core::provider::hooks::runs(hook.event))
            .collect::<Vec<_>>(),
    });
    if let (Some(request), Some(fields)) = (request.as_object_mut(), fields.as_object()) {
        request.extend(fields.clone());
    }
    request.to_string()
}

#[must_use]
pub fn steer_line(text: &str, images: &[Image]) -> String {
    // `/compact` alone summarizes the conversation where the turn is, and the turn carries on.
    if images.is_empty() && text.trim() == "/compact" {
        return json!({"type": "compact"}).to_string();
    }
    let images: Vec<Value> = images
        .iter()
        .map(|i| json!({"mediaType": i.media_type, "data": i.data}))
        .collect();
    json!({"type": "steer", "text": text, "images": images}).to_string()
}

/// Stops the turn under way: the agent ends its reply and the call it is on, saves the
/// conversation, and exits.
#[must_use]
pub fn interrupt() -> String {
    json!({"type": "interrupt"}).to_string()
}

/// A new compact window for the turn under way, which it compacts by from its next step.
#[must_use]
pub fn compact_window_line(window: u64) -> String {
    json!({"type": "compactWindow", "window": window}).to_string()
}

/// The result of an MCP tool call, for the agent.
#[must_use]
pub fn mcp_reply(id: &Value, result: Result<String, Error>) -> String {
    let (output, error) = match result {
        Ok(text) => (text, false),
        Err(error) => (error.to_string(), true),
    };
    json!({"type": "reply", "id": id, "output": output, "error": error}).to_string()
}

#[must_use]
pub fn approval_reply(
    reply: &Value,
    allow: bool,
    answers: &HashMap<String, Vec<String>>,
) -> String {
    json!({"type": "reply", "id": reply["id"], "allow": allow, "answers": answers}).to_string()
}

pub fn parse(v: &Value, message_id: &str) -> Vec<Parsed> {
    let text = |key: &str| v[key].as_str().unwrap_or_default();
    match v["type"].as_str() {
        Some("api.session") => vec![Parsed::SessionId(text("id").into())],
        Some("api.session_lost") => vec![Parsed::SessionLost],
        Some("api.goal_review_requested") => v["id"]
            .as_u64()
            .map(Parsed::GoalReviewRequested)
            .into_iter()
            .collect(),
        Some("api.goal_review") => vec![Parsed::GoalReview(v["result"].clone())],
        Some("api.commands") => vec![Parsed::SlashCommands(
            v["commands"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    Some(ProviderSlashCommand {
                        name: c["name"].as_str()?.into(),
                        description: c["description"].as_str().map(String::from),
                    })
                })
                .collect(),
        )],
        Some("api.text") => vec![text_delta(message_id, text("delta"))],
        Some("api.reasoning") => vec![thinking(message_id, text("delta"))],
        Some("api.tool") => {
            let name = crate::core::harness::tools::display_name(text("name"));
            let parent = v["parent"].as_str();
            let mut start = ToolStart::new(text("id"), name, text("summary").into());
            start.parent = parent;
            let mut out = vec![tool_started(message_id, start)];
            out.extend(parent.map(|parent| Parsed::Decided(parent.into())));
            out
        }
        Some("api.tool_done") => {
            let mut out = vec![tool_finished(
                message_id,
                text("id"),
                v["error"] == true,
                text("output"),
            )];
            if let Some(path) = v["path"].as_str() {
                out.push(file_touched(message_id, path.into()));
            }
            out
        }
        Some("api.todos") => {
            let steps = v["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| PlanStep {
                    text: s["text"].as_str().unwrap_or_default().into(),
                    status: crate::core::provider::step_status(s["status"].as_str()),
                })
                .collect();
            vec![Parsed::Event(ChatEvent::PlanUpdated {
                message_id: message_id.into(),
                steps,
            })]
        }
        Some("api.approval") => vec![Parsed::Approval {
            title: text("title").into(),
            detail: crate::core::provider::one_line(text("detail")),
            reply: json!({"id": v["id"]}),
            questions: Vec::new(),
            target: serde_json::from_value(v["kind"].clone()).ok().map(|kind| {
                let resources = v["resources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str);
                Target::new(kind, resources)
            }),
        }],
        Some("api.check") => serde_json::from_value(v["kind"].clone()).ok().map_or_else(
            // A check names its kind; without one it runs.
            || {
                vec![Parsed::Send(approval_reply(
                    &json!({"id": v["id"]}),
                    true,
                    &HashMap::new(),
                ))]
            },
            |kind| {
                let resources = v["resources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str);
                vec![Parsed::Check {
                    title: text("title").into(),
                    detail: crate::core::provider::one_line(text("detail")),
                    reply: json!({"id": v["id"]}),
                    target: Target::new(kind, resources),
                }]
            },
        ),
        Some("api.question") => {
            let questions: Vec<Question> = v["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|q| Question {
                    id: q["id"].as_str().unwrap_or_default().into(),
                    header: q["header"].as_str().unwrap_or_default().into(),
                    question: q["question"].as_str().unwrap_or_default().into(),
                    options: q["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|o| QuestionOption {
                            label: o["label"].as_str().unwrap_or_default().into(),
                            description: o["description"].as_str().unwrap_or_default().into(),
                        })
                        .collect(),
                    multi_select: q["multiSelect"] == true,
                })
                .collect();
            vec![Parsed::Approval {
                title: "Question".into(),
                detail: questions
                    .first()
                    .map(|q| q.question.clone())
                    .unwrap_or_default(),
                reply: json!({"id": v["id"]}),
                questions,
                target: None,
            }]
        }
        Some("api.usage") => {
            let count = |key: &str| v[key].as_u64().unwrap_or(0);
            vec![Parsed::RequestUsage {
                request_id: text("id").into(),
                usage: TokenUsage {
                    input: count("input"),
                    cache_read: count("cacheRead"),
                    cache_write: count("cacheWrite"),
                    output: count("output"),
                    context: count("context"),
                    first_token_ms: v["firstTokenMs"].as_u64(),
                    output_per_second: v["outputPerSecond"].as_u64(),
                    cost_micros: None,
                    ..TokenUsage::default()
                },
                top_level: true,
                model: None,
            }]
        }
        Some("api.compacting") => vec![Parsed::Compacting],
        Some("api.compacted") => vec![Parsed::Compacted(v["summary"].as_str().map(str::to_string))],
        Some("api.retry") => vec![Parsed::Retrying {
            reason: text("reason").into(),
            attempt: v["attempt"].as_u64().and_then(|n| u32::try_from(n).ok()),
            max_attempts: v["max"].as_u64().and_then(|n| u32::try_from(n).ok()),
        }],
        Some("api.mcp_call") => vec![Parsed::McpCall {
            id: v["id"].clone(),
            server: text("server").into(),
            tool: text("tool").into(),
            arguments: v["arguments"].clone(),
        }],
        Some("api.steered") => vec![Parsed::Steered],
        Some("api.error") => vec![Parsed::Error(text("message").into())],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scripts_calls_are_one_decision() {
        let event =
            json!({"type": "api.tool", "id": "c-1", "name": "grep", "summary": "x", "parent": "c"});
        let out = parse(&event, "m");
        assert!(matches!(out.as_slice(), [Parsed::Event(_), Parsed::Decided(id)] if id == "c"));
        let top = json!({"type": "api.tool", "id": "c", "name": "code", "summary": "x"});
        assert_eq!(parse(&top, "m").len(), 1);
    }
}
