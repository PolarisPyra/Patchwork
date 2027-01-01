//! Requests Grok sends Patchwork: permission prompts, questions, plan approvals, and MCP
//! elicitation.

use serde_json::{Value, json};

use crate::core::chats::{Question, QuestionOption};
use crate::core::provider::{Parsed, TurnSpec, one_line};

use super::tools::permission_call;

pub(super) fn handle_server_request(v: &Value, spec: &TurnSpec) -> Parsed {
    let method = v["method"].as_str().unwrap_or("<missing>");
    let name = method.strip_prefix('_').unwrap_or(method);
    match name {
        "session/request_permission" => permission_request(v, spec),
        "x.ai/ask_user_question" => match question_request(v) {
            Some(parsed) => parsed,
            None => unsupported(v, method),
        },
        "x.ai/exit_plan_mode" => plan_request(v),
        // Patchwork shows no MCP elicitation forms, so it declines them cleanly instead of
        // leaving the server waiting on an error.
        "x.ai/mcp/elicit" => {
            crate::core::orchestration::approvals::diagnostics::note_unmapped_method("grok", name);
            reply(v, &json!({"outcome": "decline"}))
        }
        _ => unsupported(v, method),
    }
}

fn reply(v: &Value, result: &Value) -> Parsed {
    Parsed::Send(json!({"jsonrpc": "2.0", "id": v["id"], "result": result}).to_string())
}

fn unsupported(v: &Value, method: &str) -> Parsed {
    crate::core::orchestration::approvals::diagnostics::note_unmapped_method("grok", method);
    Parsed::Send(
        json!({
            "jsonrpc": "2.0",
            "id": v["id"],
            "error": {"code": -32601, "message": "Method not supported by Patchwork"},
        })
        .to_string(),
    )
}

/// Maps a `session/request_permission` request to a Patchwork approval.
fn permission_request(v: &Value, spec: &TurnSpec) -> Parsed {
    let params = &v["params"];
    let tool = &params["toolCall"];
    let options = params["options"].as_array().map_or(&[][..], Vec::as_slice);
    // Patchwork asks about each call, so a one-off answer is preferred; a lasting one only
    // when Grok offers nothing else.
    let kind = |kind: &str| {
        options
            .iter()
            .find(move |option| option["kind"].as_str() == Some(kind))
    };
    let allow_option = kind("allow_once")
        .or_else(|| kind("allow_always"))
        .and_then(|option| option["optionId"].as_str());
    let deny_option = kind("reject_once")
        .or_else(|| kind("reject_always"))
        .and_then(|option| option["optionId"].as_str());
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

/// Maps an `x.ai/ask_user_question` request to Patchwork's question card.
fn question_request(v: &Value) -> Option<Parsed> {
    let params = &v["params"];
    let tool_call_id = params["toolCallId"].as_str().unwrap_or_default();
    let list = params["questions"].as_array()?;
    let mut questions = Vec::new();
    let mut texts = serde_json::Map::new();
    for (index, question) in list.iter().enumerate() {
        let text = question["question"]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())?;
        let options: Vec<QuestionOption> = question["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                let label = option["label"]
                    .as_str()
                    .map(str::trim)
                    .filter(|label| !label.is_empty())?;
                Some(QuestionOption {
                    label: label.to_string(),
                    description: option["description"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .into(),
                })
            })
            .collect();
        let multi_select = ["multiSelect", "multi_select"]
            .iter()
            .any(|key| question[*key].as_bool() == Some(true));
        let id = format!("question-{index}");
        texts.insert(id.clone(), json!(text));
        questions.push(Question {
            id,
            header: "Question".into(),
            question: text.to_string(),
            options,
            multi_select,
        });
    }
    let first = questions.first()?.question.clone();
    Some(Parsed::Approval {
        title: "Question".into(),
        detail: one_line(&first),
        reply: json!({
            "id": v["id"],
            "kind": "question",
            "tool_call_id": tool_call_id,
            "questions": texts,
        }),
        questions,
        target: None,
    })
}

/// Maps an `x.ai/exit_plan_mode` request to a plan review approval.
fn plan_request(v: &Value) -> Parsed {
    let params = &v["params"];
    let plan = params["planContent"]
        .as_str()
        .map(str::trim)
        .filter(|plan| !plan.is_empty());
    let detail = match plan {
        Some(plan) => {
            let preview: Vec<&str> = plan.lines().take(10).collect();
            let mut line = one_line(&preview.join(" "));
            if line.chars().count() > 400 {
                line = line.chars().take(399).collect::<String>() + "…";
            }
            line
        }
        None => "Grok finished planning without writing a plan.".into(),
    };
    Parsed::Approval {
        title: "Review plan".into(),
        detail,
        reply: json!({
            "id": v["id"],
            "kind": "plan",
            "tool_call_id": params["toolCallId"],
        }),
        questions: Vec::new(),
        target: None,
    }
}
