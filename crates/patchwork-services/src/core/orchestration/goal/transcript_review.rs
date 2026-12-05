//! A goal review for agents that cannot fork their own session: a small model reads the
//! transcript since the goal began and judges whether the goal is met.

use std::sync::atomic::Ordering;

use crate::core::chats::{Chat, GoalStatus, Role, StepStatus, title};
use crate::core::orchestration::goal::claude_review::{Outcome, precheck};
use crate::core::orchestration::turn::start::Turn;
use crate::core::provider::AgentKind;

const REVIEW_SCHEMA: &str = r#"{"type":"object","properties":{"verdict":{"type":"string","enum":["done","continue","blocked","paused"]},"reason":{"type":"string","minLength":1}},"required":["verdict","reason"],"additionalProperties":false}"#;
const MAX_TRANSCRIPT_CHARS: usize = 40_000;
const MAX_TOOL_OUTPUT_CHARS: usize = 600;
const START_MARGIN_MS: u64 = 60_000;

fn reviews(agent: AgentKind) -> bool {
    matches!(
        agent,
        AgentKind::Antigravity | AgentKind::Qwen | AgentKind::Kimi | AgentKind::Auggie
    )
}

fn head(text: &str, limit: usize) -> String {
    let mut cut: String = text.chars().take(limit).collect();
    if cut.len() < text.len() {
        cut.push_str(" [cut]");
    }
    cut
}

fn tail(text: &str, limit: usize) -> &str {
    let count = text.chars().count();
    if count <= limit {
        return text;
    }
    let start = text
        .char_indices()
        .nth(count - limit)
        .map_or(0, |(index, _)| index);
    &text[start..]
}

fn transcript(chat: &Chat, since: u64) -> String {
    let mut lines = Vec::new();
    for message in chat
        .messages
        .iter()
        .filter(|message| message.created_at + START_MARGIN_MS >= since && !message.queued)
    {
        let speaker = match message.role {
            Role::User => "User",
            Role::Assistant => "Agent",
        };
        if !message.text.trim().is_empty() {
            lines.push(format!("{speaker}: {}", message.text.trim()));
        }
        for tool in &message.tools {
            let status = match tool.status {
                StepStatus::Pending => "pending",
                StepStatus::Running => "running",
                StepStatus::Done => "done",
                StepStatus::Error => "failed",
            };
            lines.push(format!("Tool {} ({status}): {}", tool.name, tool.summary));
            if let Some(output) = tool
                .output
                .as_deref()
                .filter(|output| !output.trim().is_empty())
            {
                lines.push(format!(
                    "Output: {}",
                    head(output.trim(), MAX_TOOL_OUTPUT_CHARS)
                ));
            }
        }
        if let Some(error) = message.error.as_deref() {
            lines.push(format!("Error: {error}"));
        }
    }
    tail(&lines.join("\n"), MAX_TRANSCRIPT_CHARS).to_string()
}

fn verdict(answer: &serde_json::Value) -> Option<(GoalStatus, Option<String>)> {
    let candidate = match answer.as_str() {
        Some(text) => text.to_string(),
        None => answer.to_string(),
    };
    let value = crate::providers::core::parse_goal_review(&candidate)?;
    let status = match value["verdict"].as_str() {
        Some("done") => GoalStatus::Complete,
        Some("continue") => GoalStatus::Active,
        Some("blocked") => GoalStatus::Blocked,
        _ => GoalStatus::Paused,
    };
    Some((status, value["reason"].as_str().map(String::from)))
}

/// The review of the goal the turn worked on, for agents whose own session cannot be forked.
/// None when the agent is not one of them, or no model answered, so the shared loop decides.
pub(in crate::core::orchestration) fn review(turn: &Turn, live_children: bool) -> Option<Outcome> {
    if !reviews(turn.agent) {
        return None;
    }
    let (chat, goal, last_user) = match precheck(turn, live_children)? {
        Ok(ready) => ready,
        Err(outcome) => return Some(outcome),
    };
    let text = transcript(&chat, goal.started_at);
    if text.trim().is_empty() {
        return None;
    }
    let tokens = turn.core.store.settings().tokens;
    let writer = title::Writer {
        model: tokens.title_model.clone(),
        local_only: tokens.titles_local_only,
        account: turn.core.chat_account(&turn.chat_id).ok().flatten(),
    };
    let prompt = crate::providers::core::goal_review_prompt(&goal.objective);
    let answer = title::ask(
        &title::Request {
            prompt: &prompt,
            schema: REVIEW_SCHEMA,
            label: "Session",
            input: &text,
        },
        None,
        None,
        &writer,
    )?;
    if turn.cancelled.load(Ordering::SeqCst) {
        return None;
    }
    let (status, reason) = verdict(&answer)?;
    Some(((goal, last_user, status, reason), None))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{tail, verdict};
    use crate::core::chats::GoalStatus;

    #[test]
    fn transcript_keeps_its_most_recent_end() {
        assert_eq!(tail("abcdef", 3), "def");
        assert_eq!(tail("ééé", 2), "éé");
        assert_eq!(tail("ab", 5), "ab");
    }

    #[test]
    fn verdict_reads_an_object_or_its_text() {
        let object = json!({"verdict":"blocked","reason":"Needs a key"});
        assert_eq!(
            verdict(&object),
            Some((GoalStatus::Blocked, Some("Needs a key".into())))
        );
        let text = json!(r#"{"verdict":"done","reason":"Shipped"}"#);
        assert_eq!(
            verdict(&text).map(|(status, _)| status),
            Some(GoalStatus::Complete)
        );
        assert!(verdict(&json!({"verdict":"done","reason":""})).is_none());
    }
}
