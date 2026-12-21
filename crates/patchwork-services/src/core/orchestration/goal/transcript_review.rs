//! A goal review for agents that cannot fork their own session: a small model reads the
//! transcript since the goal began and judges whether the goal is met.

use std::sync::atomic::Ordering;

use crate::core::chats::transcript::transcript;
use crate::core::chats::{GoalStatus, title};
use crate::core::orchestration::goal::claude_review::{Outcome, precheck};
use crate::core::orchestration::turn::start::Turn;
use crate::core::provider::{AgentKind, ProviderKind};

const REVIEW_SCHEMA: &str = r#"{"type":"object","properties":{"verdict":{"type":"string","enum":["done","continue","blocked","paused"]},"reason":{"type":"string","minLength":1}},"required":["verdict","reason"],"additionalProperties":false}"#;

fn reviews(agent: AgentKind) -> bool {
    agent != AgentKind::Claude && !agent.capabilities().native_goals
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
