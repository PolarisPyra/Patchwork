//! The control requests Claude Code sends while a turn runs: permission prompts and questions, read into approvals.

use serde_json::Value;
use crate::harness::target::claude_target;
use crate::core::chats::Question;
use crate::core::chats::QuestionOption;
use crate::core::provider::one_line;
use crate::core::provider::Parsed;
use crate::core::provider::summarize;

/// A `can_use_tool` request becomes an approval; other control requests are refused.
pub(super) fn claude_control_request(v: &Value, root: &str) -> Parsed {
    let request = &v["request"];
    if request["subtype"] != "can_use_tool" {
        let subtype = request["subtype"].as_str().unwrap_or("<missing>");
        crate::core::orchestration::approvals::diagnostics::note_unmapped_method("claude", subtype);
        return Parsed::Send(
            serde_json::json!({
                "type": "control_response",
                "response": {
                    "subtype": "error",
                    "request_id": v["request_id"],
                    "error": "Not supported by Patchwork",
                },
            })
            .to_string(),
        );
    }
    let tool = request["tool_name"].as_str().unwrap_or("a tool");
    let reply = serde_json::json!({"request_id": v["request_id"], "input": request["input"]});
    if tool == "AskUserQuestion" {
        let questions = claude_questions(&request["input"]);
        return Parsed::Approval {
            title: "Question".into(),
            detail: questions
                .first()
                .map(|q| q.question.clone())
                .unwrap_or_default(),
            reply,
            questions,
            target: None,
        };
    }
    let title = match tool {
        "Bash" => "Run command".to_string(),
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => "Edit file".to_string(),
        _ => format!("Use {}", request["display_name"].as_str().unwrap_or(tool)),
    };
    let mut detail = summarize(&request["input"], root);
    if detail.is_empty() {
        detail = one_line(request["description"].as_str().unwrap_or_default());
    }
    Parsed::Approval {
        title,
        detail,
        reply,
        questions: vec![],
        target: claude_target(tool, &request["input"], root),
    }
}

/// `AskUserQuestion`'s questions. Claude takes each answer back under the question's text.
fn claude_questions(input: &Value) -> Vec<Question> {
    let questions = input["questions"].as_array().map_or(&[][..], Vec::as_slice);
    questions
        .iter()
        .filter_map(|q| {
            let question = q["question"].as_str()?.to_string();
            let options = q["options"].as_array().map_or(&[][..], Vec::as_slice);
            Some(Question {
                id: question.clone(),
                header: q["header"].as_str().unwrap_or_default().into(),
                question,
                options: options
                    .iter()
                    .filter_map(|o| {
                        Some(QuestionOption {
                            label: o["label"].as_str()?.into(),
                            description: o["description"].as_str().unwrap_or_default().into(),
                        })
                    })
                    .collect(),
                multi_select: q["multiSelect"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn question_round_trip() {
        let input = serde_json::json!({"questions":[
            {"header":"Files","question":"Which files?","multiSelect":true,
             "options":[{"label":"A"},{"label":"B"}]},
            {"header":"Mode","question":"Which mode?","multiSelect":false,
             "options":[{"label":"Quick"},{"label":"Full"}]}
        ]});
        let events = super::super::parse(
            &serde_json::json!({
                "type":"control_request","request_id":"q1",
                "request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":input}
            }),
            ".",
            "message",
        );
        let [
            Parsed::Approval {
                questions,
                reply,
                target: None,
                ..
            },
        ] = events.as_slice()
        else {
            panic!("expected a questionnaire");
        };
        assert_eq!(questions.len(), 2);
        assert!(questions[0].multi_select);
        let response = super::super::approval_reply(
            reply,
            true,
            &[
                (questions[0].id.clone(), vec!["A".into(), "B".into()]),
                (questions[1].id.clone(), vec!["Custom".into()]),
            ]
            .into(),
        );
        let value: Value = serde_json::from_str(&response).expect("control response");
        assert_eq!(value["response"]["request_id"], "q1");
        let updated = &value["response"]["response"]["updatedInput"];
        assert_eq!(updated["questions"], input["questions"]);
        assert_eq!(
            updated["answers"],
            serde_json::json!({"Which files?":"A, B","Which mode?":"Custom"})
        );
    }
}
