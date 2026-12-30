//! Reads what `codex app-server` sends back into agent events.

use serde_json::{Value, json};
use super::subagents::{SUBAGENT_READ, subagent_call, subagent_started};

use crate::core::permissions::Target;
use crate::core::events::ChatEvent;
use crate::core::chats::TokenUsage;
use crate::core::chats::PlanStep;
use crate::core::permissions::PermissionKind;
use crate::core::chats::Question;
use crate::core::chats::QuestionOption;
use crate::core::chats::Refusal;
use crate::core::provider::file_touched;
use crate::core::provider::one_line;
use crate::core::provider::Parsed;
use crate::core::provider::relative;
use crate::core::provider::text_delta;
use crate::core::provider::thinking;
use crate::core::provider::tool_finished;
use crate::core::provider::say_at_start;
use crate::core::provider::tool_started;
use crate::core::provider::ToolStart;
use crate::core::provider::TurnSpec;

use super::{
    begin, GOAL_CLEAR_REQUEST, GOAL_PRE_CLEAR_REQUEST, GOAL_PRE_GET_REQUEST,
    GOAL_PRE_PAUSE_REQUEST, GOAL_CONTROL_REQUEST, GOAL_QUESTION_PAUSE_REQUEST, GOAL_START_REQUEST,
    INTERRUPT_REQUEST, SKILLS_REQUEST, STEER_REQUEST, TURN_REQUEST, chat_params, CHAT_REQUEST,
    BARE_CHAT_REQUEST, bare_chat_request,
};

/// Maps `item/started` / `item/completed`.
pub(super) fn codex_item(
    completed: bool,
    params: &Value,
    spec: &TurnSpec,
    message_id: &str,
    out: &mut Vec<Parsed>,
) {
    let item = &params["item"];
    let root = spec.root;
    let id = item["id"].as_str().unwrap_or_default();
    let failed = matches!(
        item["status"].as_str(),
        Some("failed" | "declined" | "cancelled" | "interrupted")
    );
    match item["type"].as_str() {
        // A subagent starting or ending. Its own frames come under its chat, `agentThreadId`,
        // which is also the id of the call that shows it. Its path ends in the name the model
        // gave it; the agent it runs as is on its chat, so the call shows once that is read.
        Some("subAgentActivity") => {
            let Some(chat) = item["agentThreadId"].as_str().filter(|s| !s.is_empty()) else {
                return;
            };
            match item["kind"].as_str() {
                Some("started") if !completed => {
                    let name = item["agentPath"]
                        .as_str()
                        .unwrap_or_default()
                        .rsplit('/')
                        .next()
                        .unwrap_or_default()
                        .trim();
                    let model = item["model"].as_str();
                    if name.is_empty() {
                        out.push(Parsed::Send(
                            json!({"id": format!("{SUBAGENT_READ} {chat} {name}"), "method": "thread/read",
                                "params": {"threadId": chat}})
                            .to_string(),
                        ));
                    } else {
                        out.push(subagent_call(
                            chat, name, None, model, None, spec, message_id,
                        ));
                    }
                }
                Some("completed") if completed => {
                    let output = item["error"]
                        .as_str()
                        .or_else(|| item["summary"].as_str())
                        .unwrap_or_default();
                    out.push(tool_finished(message_id, chat, failed, output));
                }
                Some("interrupted") if completed => {
                    let output = item["error"]
                        .as_str()
                        .or_else(|| item["summary"].as_str())
                        .unwrap_or("Subagent was interrupted.");
                    out.push(tool_finished(message_id, chat, true, output));
                }
                _ => {}
            }
        }
        Some("collabAgentToolCall") => {
            let tool = item["tool"].as_str().unwrap_or_default();
            if completed && tool == "spawnAgent" && !failed {
                let prompt = item["prompt"].as_str();
                let model = item["model"].as_str();
                for receiver in item["receiverThreadIds"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    out.push(subagent_call(
                        receiver, "subagent", prompt, model, prompt, spec, message_id,
                    ));
                }
            }
            if completed && let Some(states) = item["agentsStates"].as_object() {
                for (receiver, state) in states {
                    if receiver.is_empty() {
                        continue;
                    }
                    let message = state["message"].as_str().unwrap_or_default();
                    match state["status"].as_str() {
                        Some("completed") => {
                            out.push(tool_finished(message_id, receiver, false, message));
                        }
                        Some("errored") => {
                            let output = if message.is_empty() {
                                "Subagent failed."
                            } else {
                                message
                            };
                            out.push(tool_finished(message_id, receiver, true, output));
                        }
                        Some("interrupted" | "shutdown") => {
                            let output = if message.is_empty() {
                                "Subagent was stopped."
                            } else {
                                message
                            };
                            out.push(tool_finished(message_id, receiver, true, output));
                        }
                        _ => {}
                    }
                }
            }
        }
        Some("plan") if completed => {
            let text = item["text"].as_str().unwrap_or_default().trim();
            if !text.is_empty() {
                out.push(Parsed::Event(ChatEvent::PlanProposed {
                    message_id: message_id.into(),
                    text: text.into(),
                }));
            }
        }
        Some("agentMessage") if completed => {
            if item["delivery"].as_str() == Some("async") {
                let questions = codex_async_questions(&item["questions"]);
                if !questions.is_empty() {
                    let detail = questions
                        .first()
                        .map(|q| q.question.clone())
                        .unwrap_or_default();
                    let thread_id = params["threadId"].as_str().unwrap_or_default();
                    let turn_id = params["turnId"].as_str().unwrap_or_default();
                    let item_key = if id.is_empty() { detail.as_str() } else { id };
                    let call_id = format!("codex-async:{thread_id}:{turn_id}:{item_key}");
                    out.push(Parsed::Approval {
                        title: "Question".into(),
                        detail,
                        reply: json!({
                            crate::core::provider::antigravity::BY_MESSAGE: true,
                            "call_id": call_id,
                        }),
                        questions,
                        target: None,
                    });
                    return;
                }
            }
            let text = item["text"].as_str().unwrap_or_default();
            if !text.is_empty() {
                out.push(text_delta(message_id, text));
            }
        }
        Some("commandExecution") => {
            let command = bare_command(item["command"].as_str().unwrap_or_default());
            out.push(tool_started(
                message_id,
                ToolStart::new(id, "Shell", one_line(&command)),
            ));
            if completed {
                let exit_failed = item["exitCode"].as_i64().is_some_and(|c| c != 0);
                let output = item["aggregatedOutput"].as_str().unwrap_or_default();
                out.push(tool_finished(message_id, id, failed || exit_failed, output));
            }
        }
        Some("mcpToolCall") => {
            let summary = format!(
                "{}.{}",
                item["server"].as_str().unwrap_or_default(),
                item["tool"].as_str().unwrap_or_default()
            );
            let mut started = tool_started(message_id, ToolStart::new(id, "MCP", summary));
            say_at_start(&mut started, &item["arguments"]);
            out.push(started);
            if completed {
                let output: Vec<&str> = item["result"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c["text"].as_str())
                    .collect();
                out.push(tool_finished(message_id, id, failed, &output.join("\n")));
            }
        }
        Some("webSearch") => {
            let query = item["query"].as_str().unwrap_or_default();
            out.push(tool_started(
                message_id,
                ToolStart::new(id, "WebSearch", one_line(query)),
            ));
            if completed {
                out.push(tool_finished(message_id, id, false, ""));
            }
        }
        Some("fileChange") => {
            let paths: Vec<String> = item["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c["path"].as_str())
                .map(|p| relative(root, p))
                .collect();
            out.push(tool_started(
                message_id,
                ToolStart::new(id, "Edit", one_line(&paths.join(", "))),
            ));
            if completed {
                if !failed {
                    out.extend(paths.into_iter().map(|p| file_touched(message_id, p)));
                }
                out.push(tool_finished(message_id, id, failed, ""));
            }
        }
        _ => {}
    }
}

/// The command the model wrote, without the `/bin/zsh -lc '…'` Codex wraps each one in to run it
/// in the login shell. Approvals already show it bare, so a command reads the same in both.
fn bare_command(command: &str) -> String {
    match shell_words(command).as_slice() {
        [shell, flag, inner]
            if matches!(
                shell.rsplit('/').next(),
                Some("sh" | "bash" | "zsh" | "dash")
            ) && matches!(flag.as_str(), "-c" | "-lc") =>
        {
            inner.clone()
        }
        _ => command.to_string(),
    }
}

/// `line` split into words with a POSIX shell's quoting removed.
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                word.extend(chars.by_ref().take_while(|&c| c != '\''));
            }
            '"' => {
                in_word = true;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some(e @ ('"' | '\\' | '$' | '`')) => word.push(e),
                            Some(e) => word.extend(['\\', e]),
                            None => word.push('\\'),
                        },
                        c => word.push(c),
                    }
                }
            }
            '\\' => {
                in_word = true;
                word.extend(chars.next());
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
}

/// Maps a request Codex sends us. Approvals wait for the user; anything else is refused.
fn codex_server_request(v: &Value) -> Parsed {
    let params = &v["params"];
    let reason = params["reason"].as_str().filter(|r| !r.is_empty());
    let (title, detail, target) = match v["method"].as_str() {
        Some("item/commandExecution/requestApproval") => (
            "Run command",
            params["command"].as_str().or(reason).unwrap_or_default(),
            Target::new(PermissionKind::Command, params["command"].as_str()),
        ),
        // The request names no files; a folder it wants to write in, at most.
        Some("item/fileChange/requestApproval") => (
            "Edit files",
            reason
                .or(params["grantRoot"].as_str())
                .unwrap_or("Apply the proposed file changes"),
            Target::new(PermissionKind::Edit, params["grantRoot"].as_str()),
        ),
        Some("item/tool/requestUserInput") if !codex_questions(&params["questions"]).is_empty() => {
            let questions = codex_questions(&params["questions"]);
            return Parsed::Approval {
                title: "Question".into(),
                detail: questions
                    .first()
                    .map(|q| q.question.clone())
                    .unwrap_or_default(),
                reply: json!({"id": v["id"], "question": true, "async_question": params["isBlocking"] == false}),
                questions,
                target: None,
            };
        }
        _ => {
            let method = v["method"].as_str().unwrap_or("<missing>");
            crate::core::orchestration::approvals::diagnostics::note_unmapped_method(
                "codex", method,
            );
            return Parsed::Send(
                json!({"id": v["id"], "error": {"code": -32601, "message": "Not supported by Patchwork"}})
                    .to_string(),
            );
        }
    };
    Parsed::Approval {
        title: title.into(),
        detail: one_line(detail),
        reply: json!({"id": v["id"]}),
        questions: vec![],
        target: Some(target),
    }
}

/// The questions of a `request_user_input` call, each answered under its own id.
fn codex_questions(questions: &Value) -> Vec<Question> {
    let questions = questions.as_array().map_or(&[][..], Vec::as_slice);
    questions
        .iter()
        .filter_map(|q| {
            let options = q["options"].as_array().map_or(&[][..], Vec::as_slice);
            Some(Question {
                id: q["id"].as_str()?.into(),
                header: q["header"].as_str().unwrap_or_default().into(),
                question: q["question"].as_str()?.into(),
                options: options
                    .iter()
                    .filter_map(|o| {
                        Some(QuestionOption {
                            label: o["label"].as_str()?.into(),
                            description: o["description"].as_str().unwrap_or_default().into(),
                        })
                    })
                    .collect(),
                multi_select: false,
            })
        })
        .collect()
}

/// Structured questions carried on a completed async `agentMessage` (`delivery == "async"`).
fn codex_async_questions(questions: &Value) -> Vec<Question> {
    let questions = questions.as_array().map_or(&[][..], Vec::as_slice);
    questions
        .iter()
        .enumerate()
        .filter_map(|(index, q)| {
            let text = q["title"]
                .as_str()
                .or_else(|| q["question"].as_str())?
                .trim();
            if text.is_empty() {
                return None;
            }
            let id = q["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| index.to_string(), str::to_owned);
            let header = q["header"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Question")
                .to_owned();
            let options = q["options"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter_map(|o| {
                    if let Some(label) = o.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        return Some(QuestionOption {
                            label: label.to_owned(),
                            description: String::new(),
                        });
                    }
                    let label = o["label"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?;
                    Some(QuestionOption {
                        label: label.to_owned(),
                        description: o["description"].as_str().unwrap_or_default().to_owned(),
                    })
                })
                .collect();
            Some(Question {
                id,
                header,
                question: text.to_owned(),
                options,
                multi_select: q["multiSelect"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

fn native_goal(params: &Value) -> Option<Parsed> {
    Some(Parsed::NativeGoal {
        thread_id: params["threadId"].as_str()?.into(),
        objective: params["goal"]["objective"].as_str()?.into(),
        status: params["goal"]["status"].as_str()?.into(),
    })
}

/// Maps one JSON-RPC message from `codex app-server`.
#[must_use]
pub fn parse(v: &Value, spec: &TurnSpec, message_id: &str) -> Vec<Parsed> {
    let mut out = Vec::new();
    let params = &v["params"];
    match (v.get("id"), v["method"].as_str()) {
        // A response to one of our requests.
        (Some(id), None) => {
            let error = v["error"]["message"].as_str();
            let subagent = id
                .as_str()
                .and_then(|id| id.strip_prefix(SUBAGENT_READ)?.trim_start().split_once(' '));
            if let Some((chat, name)) = subagent {
                out.push(subagent_started(chat, name, v, spec, message_id));
            } else if spec.session_id.is_some()
                && matches!(
                    id.as_u64(),
                    Some(
                        CHAT_REQUEST
                            | BARE_CHAT_REQUEST
                            | GOAL_PRE_CLEAR_REQUEST
                            | GOAL_PRE_GET_REQUEST
                    )
                )
                && error.is_some_and(|m| {
                    m.starts_with("no rollout found") || m.starts_with("thread not found")
                })
            {
                out.extend([Parsed::SessionLost, Parsed::Finished]);
            } else if id == GOAL_PRE_GET_REQUEST {
                if let Some(message) = error {
                    out.extend([Parsed::Error(message.into()), Parsed::Finished]);
                } else if let Some(thread_id) = spec.session_id {
                    let goal = v["result"].get("goal");
                    match goal {
                        Some(goal) if goal["status"] == "active" => {
                            if spec.native_goal_paused == Some(false)
                                && spec.native_goal_objective.is_none()
                            {
                                let Some(objective) = goal["objective"].as_str() else {
                                    return vec![
                                        Parsed::Error("Invalid Codex goal objective".into()),
                                        Parsed::Finished,
                                    ];
                                };
                                out.push(Parsed::TemporaryGoalPause(objective.into()));
                            }
                            out.push(Parsed::Send(json!({"id": GOAL_PRE_PAUSE_REQUEST, "method": "thread/goal/set", "params": {"threadId": thread_id, "status": "paused"}}).to_string()));
                        }
                        Some(goal)
                            if goal.is_null()
                                || matches!(
                                    goal["status"].as_str(),
                                    Some(
                                        "paused"
                                            | "complete"
                                            | "blocked"
                                            | "usageLimited"
                                            | "budgetLimited"
                                    )
                                ) =>
                        {
                            let resume_question =
                                spec.native_goal_question_resume.filter(|objective| {
                                    goal.is_null()
                                        || (goal["status"] == "paused"
                                            && goal["objective"].as_str()
                                                == Some(
                                                    super::native_objective(objective).as_ref(),
                                                ))
                                });
                            if let Some(objective) = resume_question {
                                out.push(Parsed::TemporaryGoalPause(objective.into()));
                            } else if (spec.native_goal_paused == Some(false)
                                || goal["status"] == "complete")
                                && let (Some(objective), Some(status)) =
                                    (goal["objective"].as_str(), goal["status"].as_str())
                            {
                                out.push(Parsed::NativeGoal {
                                    thread_id: thread_id.into(),
                                    objective: objective.into(),
                                    status: status.into(),
                                });
                            }
                            out.push(Parsed::Send(json!({"id": CHAT_REQUEST, "method": "thread/resume", "params": chat_params(spec, Some(thread_id))}).to_string()));
                        }
                        _ => out.extend([
                            Parsed::Error("Invalid Codex goal status".into()),
                            Parsed::Finished,
                        ]),
                    }
                }
            } else if id == GOAL_PRE_CLEAR_REQUEST || id == GOAL_PRE_PAUSE_REQUEST {
                if let Some(message) =
                    error.filter(|_| id != GOAL_PRE_CLEAR_REQUEST || v["error"]["code"] != -32601)
                {
                    out.extend([Parsed::Error(message.into()), Parsed::Finished]);
                } else if let Some(thread_id) = spec.session_id {
                    out.push(Parsed::Send(json!({"id": CHAT_REQUEST, "method": "thread/resume", "params": chat_params(spec, Some(thread_id))}).to_string()));
                }
            } else if id == GOAL_CLEAR_REQUEST {
                match error {
                    None => out.push(Parsed::SendNext),
                    Some(_) if v["error"]["code"] == -32601 => out.push(Parsed::SendNext),
                    Some(message) => out.extend([Parsed::Error(message.into()), Parsed::Finished]),
                }
            } else if id == GOAL_START_REQUEST
                || id == GOAL_CONTROL_REQUEST
                || id == GOAL_QUESTION_PAUSE_REQUEST
            {
                if let Some(message) = error {
                    out.extend([Parsed::Error(message.into()), Parsed::Finished]);
                } else if id == GOAL_QUESTION_PAUSE_REQUEST {
                    out.push(Parsed::GoalControlAcknowledged);
                }
            } else if id == TURN_REQUEST && error.is_none() {
                out.push(Parsed::ResumeTemporaryGoal);
            } else if id == SKILLS_REQUEST || id == INTERRUPT_REQUEST {
                // Nothing to do: the skills folder is only an addition, Stop sends SIGTERM to an
                // agent that does not end its turn when interrupted, and a chat with no goal of
                // Codex's own has nothing to clear.
            } else if id == STEER_REQUEST {
                out.push(match error {
                    Some(message) => Parsed::SteerRejected(message.into()),
                    None => Parsed::Steered,
                });
            } else if id == super::input::HISTORY_REQUEST {
                if let (Some(thread), Some(history)) = (spec.session_id, spec.history) {
                    if error.is_none() {
                        out.extend(begin(
                            &TurnSpec {
                                session_id: None,
                                ..*spec
                            },
                            thread,
                            None,
                        ));
                    } else if v["error"]["code"] == -32601 {
                        log::info!("Codex lacks thread/inject_items, sending quoted history");
                        let text = history.prepend(spec.text);
                        let fallback = TurnSpec {
                            text: &text,
                            history: None,
                            session_id: None,
                            ..*spec
                        };
                        out.extend(begin(&fallback, thread, None));
                    } else {
                        out.extend([
                            Parsed::Error(error.unwrap_or("History injection failed").into()),
                            Parsed::Finished,
                        ]);
                    }
                } else {
                    out.extend([
                        Parsed::Error("Missing history or thread for Codex handoff".into()),
                        Parsed::Finished,
                    ]);
                }
            } else if id == CHAT_REQUEST && error.is_some_and(|m| m.contains("approvals_reviewer"))
            {
                out.push(Parsed::Send(bare_chat_request(spec, spec.session_id)));
            } else if let Some(message) = error {
                out.extend([Parsed::Error(message.into()), Parsed::Finished]);
            } else if (id == CHAT_REQUEST || id == BARE_CHAT_REQUEST)
                && let Some(chat_id) = v["result"]["thread"]["id"].as_str()
            {
                out.push(Parsed::SessionId(chat_id.into()));
                if let Some(history) = spec.history {
                    out.push(Parsed::Send(super::input::inject(history, chat_id)));
                } else {
                    out.extend(begin(
                        spec,
                        chat_id,
                        v["result"]["thread"]["model"].as_str(),
                    ));
                }
            }
        }
        (Some(_), Some(_)) => out.push(codex_server_request(v)),
        (None, Some("serverRequest/resolved")) => {
            if let (Some(thread_id), Some(request_id)) =
                (params["threadId"].as_str(), params.get("requestId"))
            {
                out.push(Parsed::ResolvedQuestion {
                    thread_id: thread_id.into(),
                    request_id: request_id.clone(),
                });
            }
        }
        (None, Some("thread/goal/updated")) => {
            out.extend(native_goal(params));
        }
        (None, Some("item/started")) if params["item"]["type"] == "contextCompaction" => {
            out.push(Parsed::Compacting);
        }
        (None, Some("item/completed")) if params["item"]["type"] == "contextCompaction" => {
            out.push(Parsed::Compacted(None));
        }
        (None, Some(kind @ ("item/started" | "item/completed"))) => {
            codex_item(kind == "item/completed", params, spec, message_id, &mut out);
        }
        (None, Some("item/reasoning/summaryTextDelta")) => {
            let delta = params["delta"].as_str().unwrap_or_default();
            if !delta.is_empty() {
                out.push(thinking(message_id, delta));
            }
        }
        (None, Some("turn/started")) => {
            if let Some(turn_id) = params["turn"]["id"].as_str() {
                out.push(Parsed::TurnStarted(turn_id.into()));
            }
        }
        (None, Some("turn/plan/updated")) => {
            let steps = params["plan"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|step| PlanStep {
                    text: step["step"].as_str().unwrap_or_default().into(),
                    status: crate::core::provider::step_status(step["status"].as_str()),
                })
                .collect();
            out.push(Parsed::Event(ChatEvent::PlanUpdated {
                message_id: message_id.into(),
                steps,
            }));
        }
        (None, Some("error")) if params["willRetry"] == true => out.push(Parsed::Retrying {
            reason: retry_reason(&params["error"]),
            attempt: None,
            max_attempts: None,
        }),
        (None, Some("error")) => {
            if let Some(refusal) = policy_refusal(&params["error"]) {
                out.push(refused(message_id, refusal));
            } else {
                out.push(Parsed::Error(error_text(
                    &params["error"],
                    "Codex reported an error",
                )));
            }
        }
        (None, Some("turn/completed")) => {
            let turn = &params["turn"];
            if turn["status"] == "failed" {
                if let Some(refusal) = policy_refusal(&turn["error"]) {
                    out.push(refused(message_id, refusal));
                } else {
                    out.push(Parsed::Error(error_text(&turn["error"], "Turn failed")));
                }
            }
            out.push(Parsed::Finished);
        }
        (None, Some("account/rateLimits/updated")) => {
            let windows = crate::core::usage::codex::windows_from_snapshot(&params["rateLimits"]);
            if !windows.is_empty() {
                out.push(Parsed::Usage(windows));
            }
        }
        (None, Some("thread/tokenUsage/updated")) => {
            let usage = &params["tokenUsage"];
            let last = &usage["last"];
            let count = |key: &str| last[key].as_u64().unwrap_or(0);
            let cached = count("cachedInputTokens");
            out.push(Parsed::RequestUsage {
                request_id: format!(
                    "{}:{}",
                    params["turnId"].as_str().unwrap_or_default(),
                    usage["total"]["totalTokens"].as_u64().unwrap_or(0),
                ),
                usage: TokenUsage {
                    input: count("inputTokens").saturating_sub(cached),
                    cache_read: cached,
                    cache_write: 0,
                    output: count("outputTokens"),
                    context: count("totalTokens"),
                    ..Default::default()
                },
                top_level: true,
                model: None,
            });
        }
        _ => {}
    }
    out
}

/// The code Codex files an error under: a name such as `unauthorized`, or the key of an object
/// such as `{"httpConnectionFailed": {…}}`.
fn error_code(error: &Value) -> Option<&str> {
    let info = &error["codexErrorInfo"];
    info.as_str()
        .or_else(|| info.as_object()?.keys().next().map(String::as_str))
}

/// Why Codex is retrying a request, as a few words.
fn retry_reason(error: &Value) -> String {
    match error_code(error) {
        Some("serverOverloaded") => "server overloaded".into(),
        Some("rateLimitExceeded") => "rate limited".into(),
        Some("internalServerError") => "server error".into(),
        Some("httpConnectionFailed" | "responseStreamConnectionFailed") => {
            "connection failed".into()
        }
        Some("responseStreamDisconnected") => "connection dropped".into(),
        _ => crate::core::provider::one_line(error["message"].as_str().unwrap_or("request failed")),
    }
}

/// The message of a Codex error, with what to do about it when its code says.
fn error_text(error: &Value, fallback: &str) -> String {
    let message = error["message"].as_str().unwrap_or(fallback);
    let remedy = match error_code(error) {
        Some("unauthorized") => {
            "Sign in to Codex: run `codex login` in a terminal, then try again."
        }
        Some("usageLimitExceeded") => {
            "Codex's usage limit is reached. Wait for it to reset, or pick another model."
        }
        Some("contextWindowExceeded") => {
            "The conversation no longer fits the model's context. Run /compact or start a new task."
        }
        _ => return message.into(),
    };
    format!("{message}\n\n{remedy}")
}

/// A Codex error that means a safety check blocked the request, not that the turn broke.
fn policy_refusal(error: &Value) -> Option<Refusal> {
    let category = match error["codexErrorInfo"].as_str()? {
        "cyberPolicy" => "cyber",
        "misalignmentPolicyViolation" => "misalignment",
        _ => return None,
    };
    Some(Refusal {
        category: Some(category.into()),
        explanation: error["message"]
            .as_str()
            .unwrap_or("Codex blocked this request under its usage policy.")
            .into(),
    })
}

fn refused(message_id: &str, refusal: Refusal) -> Parsed {
    Parsed::Event(ChatEvent::Refused {
        message_id: message_id.into(),
        refusal,
    })
}
