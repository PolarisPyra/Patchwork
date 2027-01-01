use std::cell::Cell;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::chats::{Chat, Goal, GoalStatus, TokenUsage};
use crate::core::orchestration::goal::{forget_own, has_pending_question, last_user_message, own};
use crate::core::provider::claude::launch::OwnGoal;
use crate::core::orchestration::turn::start::Turn;
use crate::core::provider::{self, AgentKind};

const REVIEW_TIMEOUT: Duration = Duration::from_secs(120);
const STALE_CHECK_INTERVAL: Duration = Duration::from_millis(250);
const REVIEW_MODEL: &str = "haiku";
/// The goal card's reason when Claude's turn ended with its goal unmet and gave none.
const OWN_UNMET: &str = "Claude's turn ended before its goal checks found the goal met.";
/// The goal card's reason when Claude gave up on its goal and gave none.
const OWN_FAILED: &str = "Claude's goal checks gave up on the goal.";
const REVIEW_SCOPE: &str = " Judge only the work the goal asks for: messages the user sent after \
     setting it that ask for something else are separate requests and do not count against it. A \
     check that only the user can make, such as trying the change in an app the agent was told not \
     to run, is not work the agent can do: when everything else is verified and only such checks \
     remain, answer blocked and name them.";
pub(super) const REVIEW_SCHEMA: &str = r#"{"type":"object","properties":{"verdict":{"type":"string","enum":["done","continue","blocked","paused"]},"reason":{"type":"string","minLength":1}},"required":["verdict","reason"],"additionalProperties":false}"#;

/// The goal status and reason a review's `verdict` and `reason` name.
pub(super) fn reviewed(value: &Value) -> (GoalStatus, Option<String>) {
    let status = match value["verdict"].as_str() {
        Some("done") => GoalStatus::Complete,
        Some("continue") => GoalStatus::Active,
        Some("blocked") => GoalStatus::Blocked,
        _ => GoalStatus::Paused,
    };
    (status, value["reason"].as_str().map(String::from))
}

pub(super) type Review = (Goal, Option<String>, GoalStatus, Option<String>);
pub(super) type Outcome = (Review, Option<TokenUsage>);
pub(super) type Ready = (Chat, Goal, Option<String>);

fn args(session: &str, objective: &str) -> Vec<String> {
    [
        "-p".to_string(),
        crate::providers::core::goal_review_prompt(objective) + REVIEW_SCOPE,
        "--resume".into(),
        session.into(),
        "--fork-session".into(),
        "--output-format".into(),
        "json".into(),
        "--json-schema".into(),
        REVIEW_SCHEMA.into(),
        "--model".into(),
        REVIEW_MODEL.into(),
        "--tools".into(),
        String::new(),
        "--disable-slash-commands".into(),
        "--strict-mcp-config".into(),
        "--no-session-persistence".into(),
        "--settings".into(),
        r#"{"disableAllHooks":true}"#.into(),
        "--permission-mode".into(),
        "dontAsk".into(),
    ]
    .into()
}

fn parse(text: &str) -> Option<Value> {
    let output: Value = serde_json::from_str(text).ok()?;
    if output["is_error"].as_bool().unwrap_or(false) {
        return None;
    }
    let structured = &output["structured_output"];
    let candidate = if structured.is_object() {
        structured.to_string()
    } else {
        output["result"].as_str()?.to_string()
    };
    crate::providers::core::parse_goal_review(&candidate)
}

fn usage(text: &str) -> Option<TokenUsage> {
    let output: Value = serde_json::from_str(text).ok()?;
    let usage = output.get("usage")?.as_object()?;
    let count = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    let mut usage = TokenUsage {
        input: count("input_tokens"),
        output: count("output_tokens"),
        cache_read: count("cache_read_input_tokens"),
        cache_write: count("cache_creation_input_tokens"),
        ..TokenUsage::default()
    };
    usage.cost_micros = crate::core::costs::priced(Some(REVIEW_MODEL), &usage);
    Some(usage)
}

fn invoke(
    command: Command,
    args: &[String],
    stopped: impl Fn() -> bool,
) -> Option<(Option<Value>, Option<TokenUsage>)> {
    let borrowed: Vec<_> = args.iter().map(String::as_str).collect();
    let output =
        crate::providers::core::probe_command(command, &borrowed, REVIEW_TIMEOUT, |_| stopped())?;
    Some((
        output.success.then(|| parse(&output.stdout)).flatten(),
        usage(&output.stdout),
    ))
}

/// The chat, its active goal and its last user message when a review can run now, or the
/// outcome that stands in for one: a pause while subagents still run, or carrying on to the
/// messages queued meanwhile. None when there is nothing to review.
pub(super) fn precheck(turn: &Turn, live_children: bool) -> Option<Result<Ready, Outcome>> {
    let chat = turn.core.store.chat(&turn.chat_id)?;
    let goal = chat
        .goal
        .clone()
        .filter(|goal| goal.status == GoalStatus::Active)?;
    if has_pending_question(&chat) || turn.cancelled.load(Ordering::SeqCst) {
        return None;
    }
    let last_user = last_user_message(&chat);
    if live_children {
        return Some(Err((
            (
                goal,
                last_user,
                GoalStatus::Paused,
                Some("The goal review was deferred while subagents were still running.".into()),
            ),
            None,
        )));
    }
    if chat.messages.iter().any(|message| message.queued) {
        return Some(Err(((goal, last_user, GoalStatus::Active, None), None)));
    }
    Some(Ok((chat, goal, last_user)))
}

pub(in crate::core::orchestration) fn review(turn: &Turn, live_children: bool) -> Option<Outcome> {
    if turn.agent != AgentKind::Claude {
        return None;
    }
    let session = turn.session_id.as_deref()?;
    let (_, goal, last_user) = match precheck(turn, live_children)? {
        Ok(ready) => ready,
        Err(outcome) => return Some(outcome),
    };
    let remote = crate::core::system::ssh::is_remote(&turn.root);
    if !remote && own(&turn.core.store, &turn.chat_id) == Some(true) {
        let account = turn.core.chat_account(&turn.chat_id).ok().flatten();
        match provider::claude::launch::own_goal(session, account.as_ref()) {
            Some(OwnGoal::Met(reason)) => {
                return Some(((goal, last_user, GoalStatus::Complete, reason), None));
            }
            // Claude's Stop hook keeps its turn going until its checker finds the goal met or
            // gives up, as the official CLI does. Patchwork never carries the goal on over it.
            Some(OwnGoal::Failed(reason)) => {
                let reason = reason.or_else(|| Some(OWN_FAILED.into()));
                return Some(((goal, last_user, GoalStatus::Blocked, reason), None));
            }
            // The turn ended with the goal unmet and not given up, so something other than the
            // checker stopped it. Claude takes the goal up again with the next message.
            Some(OwnGoal::Unmet(reason)) => {
                let reason = reason.or_else(|| Some(OWN_UNMET.into()));
                return Some(((goal, last_user, GoalStatus::Paused, reason), None));
            }
            None => forget_own(&turn.core.store, &turn.chat_id),
        }
    }
    let result = (|| {
        let account = turn.core.chat_account(&turn.chat_id).ok()?;
        let mut command = if remote {
            provider::remote_turn_command(AgentKind::Claude).ok()?
        } else {
            provider::agent_command(AgentKind::Claude).ok()?
        };
        command.current_dir(Path::new(&turn.root));
        command.envs(turn.user_env.iter().map(|(key, value)| (key, value)));
        command.envs(provider::claude::launch::launch_env(
            turn.compact_window.load(Ordering::SeqCst),
        ));
        for key in provider::withheld_env(AgentKind::Claude, None) {
            command.env_remove(key);
        }
        if let Some(account) = account {
            crate::core::accounts::check_account(&account).ok()?;
            crate::core::accounts::apply_command(&account, &mut command);
        }
        let command = crate::core::system::ssh::supervised(command).ok()?;
        let args = args(session, &goal.objective);
        let last_check = Cell::new(Instant::now());
        invoke(command, &args, || {
            if turn.cancelled.load(Ordering::SeqCst) {
                return true;
            }
            if last_check.get().elapsed() < STALE_CHECK_INTERVAL {
                return false;
            }
            last_check.set(Instant::now());
            !turn
                .core
                .store
                .with_chat(&turn.chat_id, |chat| {
                    chat.goal.as_ref() == Some(&goal)
                        && last_user_message(chat) == last_user
                        && !chat.messages.iter().any(|message| message.queued)
                        && !has_pending_question(chat)
                })
                .unwrap_or(false)
        })
    })()
    .unwrap_or_default();
    let (result, usage) = result;
    let (status, reason) = match result {
        Some(value) => reviewed(&value),
        None => (
            GoalStatus::Paused,
            Some("The Claude goal review could not be completed.".into()),
        ),
    };
    Some(((goal, last_user, status, reason), usage))
}
