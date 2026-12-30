//! Reading what the server sends back into the events of a turn.

use super::requests::slash_commands;
use serde_json::{Value, json};
use crate::core::chats::{BackgroundTask, Question, QuestionOption, SubAgent, TaskStatus};
use crate::core::permissions::Target;
use crate::core::permissions::PermissionKind;
use crate::core::provider::Parsed;
use crate::core::provider::TaskEvent;
use crate::core::provider::ToolStart;
use crate::core::provider::TurnSpec;
use crate::core::provider::file_touched;
use crate::core::provider::one_line;
use crate::core::provider::relative;
use crate::core::provider::summarize;
use crate::core::provider::text_delta;
use crate::core::provider::thinking;
use crate::core::provider::tool_finished;
use crate::core::provider::say_at_start;
use crate::core::provider::tool_started;
use crate::core::provider::opencode::{request_usage, todo_plan, tool_name};
use crate::core::system::now_ms;

pub(in crate::core::provider::opencode) fn subagent_of(
    name: &str,
    input: &Value,
) -> Option<SubAgent> {
    if !matches!(name, "subagent" | "task") {
        return None;
    }
    let kind = input["agent"]
        .as_str()
        .or_else(|| input["subagent_type"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("subagent");
    let description = input["description"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(kind);
    Some(SubAgent {
        kind: kind.into(),
        description: description.into(),
        model: input["model"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        prompt: input["prompt"].as_str().map(String::from),
    })
}

fn unwrap_background_result(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let body = if let Some(rest) = trimmed.strip_prefix("<background-result")
        && let Some((_, after_open)) = rest.split_once('>')
    {
        after_open
            .strip_suffix("</background-result>")
            .unwrap_or(after_open)
            .trim()
    } else {
        trimmed
    };
    (!body.is_empty()).then(|| body.to_owned())
}

/// Maps one line from the bridge: the session's `opencode serve` events, and its own
/// `bridge.*` lines.
pub(in crate::core::provider::opencode) fn parse_serve(
    v: &Value,
    spec: &TurnSpec,
    message_id: &str,
) -> Vec<Parsed> {
    let data = &v["data"];
    if let Some(child_id) = v["patchworkChildSessionId"].as_str() {
        match v["type"].as_str() {
            Some("session.execution.succeeded") => {
                return vec![Parsed::Task(TaskEvent::Ended {
                    task_id: child_id.into(),
                    status: TaskStatus::Done,
                    summary: None,
                    output: None,
                })];
            }
            Some("session.execution.failed") => {
                return vec![Parsed::Task(TaskEvent::Ended {
                    task_id: child_id.into(),
                    status: TaskStatus::Failed,
                    summary: Some(message_of(v)),
                    output: None,
                })];
            }
            Some("session.execution.interrupted") => {
                return vec![Parsed::Task(TaskEvent::Ended {
                    task_id: child_id.into(),
                    status: TaskStatus::Stopped,
                    summary: None,
                    output: None,
                })];
            }
            _ => {}
        }
    }
    match v["type"].as_str() {
        Some("bridge.session") => data_str(v, "sessionID")
            .map(|id| Parsed::SessionId(id.into()))
            .into_iter()
            .collect(),
        Some("bridge.session_lost") => vec![Parsed::SessionLost],
        Some("bridge.goal_review_requested") => v["id"]
            .as_u64()
            .map(Parsed::GoalReviewRequested)
            .into_iter()
            .collect(),
        Some("bridge.goal_review") => vec![Parsed::GoalReview(v["result"].clone())],
        Some("bridge.commands") => vec![Parsed::SlashCommands(slash_commands(&v["commands"]))],
        Some("bridge.steered") => vec![Parsed::Steered],
        Some("bridge.steer_rejected") => vec![Parsed::SteerRejected(message_of(v))],
        Some("bridge.error" | "session.execution.failed") => vec![Parsed::Error(message_of(v))],
        Some("session.text.delta") => data["delta"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(|t| text_delta(message_id, t))
            .into_iter()
            .collect(),
        Some("session.reasoning.delta") => data["delta"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(|t| thinking(message_id, t))
            .into_iter()
            .collect(),
        Some("session.tool.called") => {
            let (Some(id), Some(name)) = (data["id"].as_str(), data["name"].as_str()) else {
                return Vec::new();
            };
            let is_top_level = v["patchworkParentToolId"].is_null();
            let subagent = is_top_level
                .then(|| subagent_of(name, &data["input"]))
                .flatten();
            let expect_bg = is_top_level && subagent.is_some() && name == "subagent";
            let start = match subagent {
                Some(sub) => {
                    let summary = one_line(&sub.description);
                    ToolStart {
                        id,
                        name: "Agent",
                        summary,
                        subagent: Some(sub),
                        parent: None,
                    }
                }
                None => ToolStart::new(
                    id,
                    tool_name(name),
                    one_line(&tool_summary(&data["input"], spec.root)),
                ),
            };
            let mut started = tool_started(message_id, start);
            say_at_start(&mut started, &data["input"]);
            let mut out = vec![started];
            if expect_bg {
                out.push(Parsed::Task(TaskEvent::Expected { tool_id: id.into() }));
            }
            out
        }
        Some(kind @ ("session.tool.success" | "session.tool.failed")) => {
            let Some(id) = data["id"].as_str() else {
                return Vec::new();
            };
            let failed = kind == "session.tool.failed";
            let output = if failed {
                data["error"]["message"]
                    .as_str()
                    .or_else(|| data["error"].as_str())
            } else {
                data["content"][0]["text"].as_str()
            };
            let mut out = Vec::new();
            let is_top_level = v["patchworkParentToolId"].is_null();
            if !failed
                && is_top_level
                && matches!(data["name"].as_str(), Some("subagent" | "task"))
                && let Some(child_id) = data["metadata"]["sessionID"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                && data["metadata"]["status"] == "running"
            {
                let description = data["input"]["description"]
                    .as_str()
                    .or_else(|| data["input"]["agent"].as_str())
                    .unwrap_or("Subagent");
                out.push(Parsed::Task(TaskEvent::Started {
                    task: BackgroundTask {
                        tool_id: id.into(),
                        task_id: Some(child_id.into()),
                        run_id: None,
                        kind: "agent".into(),
                        description: description.into(),
                        status: TaskStatus::Running,
                        started_at: now_ms(),
                        summary: None,
                        output: None,
                        cut_off: false,
                    },
                    task_id: child_id.into(),
                    top_level: true,
                    backgrounded: true,
                }));
            }
            out.push(tool_finished(
                message_id,
                id,
                failed,
                output.unwrap_or_default(),
            ));
            let writes = matches!(data["name"].as_str(), Some("write" | "edit" | "patch"));
            if !failed && writes {
                out.extend(
                    input_path(&data["input"])
                        .map(|p| file_touched(message_id, relative(spec.root, p))),
                );
            }
            if !failed {
                out.extend(
                    data["name"]
                        .as_str()
                        .and_then(|name| todo_plan(name, &data["input"], message_id)),
                );
            }
            out
        }
        Some("session.synthetic") if data["metadata"]["source"] == "subagent" => {
            let Some(child_id) = data["metadata"]["childID"]
                .as_str()
                .filter(|s| !s.is_empty())
            else {
                return Vec::new();
            };
            let status = match data["metadata"]["state"].as_str() {
                Some("completed") => TaskStatus::Done,
                Some("error") => TaskStatus::Failed,
                _ => TaskStatus::Stopped,
            };
            let summary = data["text"].as_str().and_then(unwrap_background_result);
            vec![Parsed::Task(TaskEvent::Ended {
                task_id: child_id.into(),
                status,
                summary,
                output: None,
            })]
        }
        Some("session.step.ended") => {
            let Some(request_id) = v["id"].as_str() else {
                return Vec::new();
            };
            vec![request_usage(request_id, &data["tokens"], &data["cost"])]
        }
        Some("permission.asked" | "permission.v2.asked") => {
            let Some(request) = data["id"].as_str() else {
                return Vec::new();
            };
            let action = data["action"].as_str().unwrap_or("act");
            let resources: Vec<&str> = data["resources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let mut reply = json!({"kind": "permission", "requestID": request});
            if let Some(session_id) = data["sessionID"].as_str() {
                reply["sessionID"] = json!(session_id);
            }
            vec![Parsed::Approval {
                title: permission_title(action).into(),
                detail: one_line(&resources.join(", ")),
                reply,
                questions: Vec::new(),
                target: permission_target(action, &resources),
            }]
        }
        Some("question.asked" | "question.v2.asked") => {
            let Some(request) = data["id"].as_str() else {
                return Vec::new();
            };
            let questions: Vec<Question> = data["questions"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(i, q)| Question {
                    id: format!("q{i}"),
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
                    multi_select: q["multiple"] == true,
                })
                .collect();
            let ids: Vec<&str> = questions.iter().map(|q| q.id.as_str()).collect();
            let mut reply = json!({"kind": "question", "requestID": request, "questions": ids});
            if let Some(session_id) = data["sessionID"].as_str() {
                reply["sessionID"] = json!(session_id);
            }
            vec![Parsed::Approval {
                title: "Question".into(),
                detail: questions
                    .first()
                    .map(|q| q.question.clone())
                    .unwrap_or_default(),
                reply,
                questions,
                target: None,
            }]
        }
        // OpenCode 2.1 asks its question tool's questions as a form, one field per question.
        Some("form.created") => {
            let form = &data["form"];
            let Some(request) = form["id"].as_str() else {
                return Vec::new();
            };
            let fields: Vec<&Value> = form["fields"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|f| f["key"].is_string() && f["hidden"] != true)
                .collect();
            let questions: Vec<Question> = fields
                .iter()
                .map(|f| Question {
                    id: f["key"].as_str().unwrap_or_default().into(),
                    header: f["title"].as_str().unwrap_or_default().into(),
                    question: f["description"]
                        .as_str()
                        .or_else(|| f["title"].as_str())
                        .unwrap_or_default()
                        .into(),
                    options: f["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|o| QuestionOption {
                            label: o["label"].as_str().unwrap_or_default().into(),
                            description: o["description"].as_str().unwrap_or_default().into(),
                        })
                        .collect(),
                    multi_select: f["type"] == "multiselect",
                })
                .collect();
            let shapes: Vec<Value> = fields
                .iter()
                .map(|f| json!({"key": f["key"], "type": f["type"]}))
                .collect();
            let mut reply = json!({"kind": "form", "requestID": request, "fields": shapes});
            if let Some(session_id) = form["sessionID"]
                .as_str()
                .or_else(|| data["sessionID"].as_str())
            {
                reply["sessionID"] = json!(session_id);
            }
            vec![Parsed::Approval {
                title: "Question".into(),
                detail: questions
                    .first()
                    .map(|q| q.question.clone())
                    .unwrap_or_default(),
                reply,
                questions,
                target: None,
            }]
        }
        Some("session.compaction.started") => vec![Parsed::Compacting],
        Some("session.compaction.ended") => vec![Parsed::Compacted(
            data["text"]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(String::from),
        )],
        Some("session.retry.scheduled") => vec![Parsed::Retrying {
            reason: crate::core::provider::one_line(&message_of(v)),
            attempt: data["attempt"].as_u64().and_then(|n| u32::try_from(n).ok()),
            max_attempts: None,
        }],
        _ => Vec::new(),
    }
}

pub(super) fn data_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().or_else(|| v["data"][key].as_str())
}

/// The message of a bridge line or a failed run.
pub(super) fn message_of(v: &Value) -> String {
    let error = &v["data"]["error"];
    v["message"]
        .as_str()
        .or_else(|| error["message"].as_str())
        .or_else(|| error["data"]["message"].as_str())
        .or_else(|| error.as_str())
        .unwrap_or("OpenCode reported an error")
        .into()
}

/// 2.x names a file `path`; 1.x `filePath`.
pub(super) fn input_path(input: &Value) -> Option<&str> {
    input["path"]
        .as_str()
        .or_else(|| input["filePath"].as_str())
}

pub(super) fn tool_summary(input: &Value, root: &str) -> String {
    match input_path(input) {
        Some(path) => relative(root, path),
        None => summarize(input, root),
    }
}

/// What a permission request asks to do, for the permission rules.
pub(super) fn permission_target(action: &str, resources: &[&str]) -> Option<Target> {
    let kind = match action {
        "edit" => PermissionKind::Edit,
        "shell" | "bash" => PermissionKind::Command,
        "external_directory" => PermissionKind::Folder,
        "webfetch" => PermissionKind::Web,
        _ if action.contains('_') && action != "doom_loop" => {
            return Some(Target::new(
                PermissionKind::Mcp,
                [resolve_opencode_mcp(action)],
            ));
        }
        _ => return None,
    };
    Some(Target::new(kind, resources.iter().copied()))
}

fn resolve_opencode_mcp(action: &str) -> String {
    let mut best: Option<(String, String, usize)> = None;
    for server in crate::core::mcp::server_names() {
        let prefix = crate::core::mcp::naming::opencode_name(&server);
        if let Some(rest) = action
            .strip_prefix(&prefix)
            .and_then(|r| r.strip_prefix('_'))
            && !rest.is_empty()
            && best.as_ref().is_none_or(|(_, _, len)| prefix.len() > *len)
        {
            best = Some((server, rest.to_string(), prefix.len()));
        }
    }
    let own = crate::core::mcp::OWN_SERVER;
    if let Some(rest) = action.strip_prefix(own).and_then(|r| r.strip_prefix('_'))
        && crate::core::mcp::is_own_tool(rest)
        && best.as_ref().is_none_or(|(_, _, len)| own.len() > *len)
    {
        return crate::core::mcp::naming::resource_id(own, rest);
    }
    match best {
        Some((server, tool, _)) => crate::core::mcp::naming::resource_id(&server, &tool),
        None => action.to_string(),
    }
}

/// What a permission request asks to do, as an approval title.
pub(super) fn permission_title(action: &str) -> &str {
    match action {
        "edit" => "Edit files",
        "shell" | "bash" => "Run a command",
        "external_directory" => "Work outside the folder",
        "webfetch" | "websearch" => "Use the web",
        other => other,
    }
}
