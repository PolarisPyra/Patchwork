use std::cell::Cell;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::chats::{Chat, Goal, GoalStatus, TokenUsage};
use crate::core::orchestration::goal::{has_pending_question, last_user_message};
use crate::core::orchestration::turn::start::Turn;
use crate::core::provider::{self, AgentKind};

const REVIEW_TIMEOUT: Duration = Duration::from_secs(120);
const STALE_CHECK_INTERVAL: Duration = Duration::from_millis(250);
const REVIEW_SCHEMA: &str = r#"{"type":"object","properties":{"verdict":{"type":"string","enum":["done","continue","blocked","paused"]},"reason":{"type":"string","minLength":1}},"required":["verdict","reason"],"additionalProperties":false}"#;

pub(super) type Review = (Goal, Option<String>, GoalStatus, Option<String>);
pub(super) type Outcome = (Review, Option<TokenUsage>);
pub(super) type Ready = (Chat, Goal, Option<String>);

fn args(session: &str, objective: &str) -> Vec<String> {
    [
        "-p".to_string(),
        crate::providers::core::goal_review_prompt(objective),
        "--resume".into(),
        session.into(),
        "--fork-session".into(),
        "--output-format".into(),
        "json".into(),
        "--json-schema".into(),
        REVIEW_SCHEMA.into(),
        "--model".into(),
        "haiku".into(),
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
    Some(TokenUsage {
        input: count("input_tokens"),
        output: count("output_tokens"),
        cache_read: count("cache_read_input_tokens"),
        cache_write: count("cache_creation_input_tokens"),
        cost_micros: crate::core::costs::reported(&output["total_cost_usd"]),
        ..TokenUsage::default()
    })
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
            account.check().ok()?;
            account.apply(&mut command);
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
        Some(value) => {
            let status = match value["verdict"].as_str() {
                Some("done") => GoalStatus::Complete,
                Some("continue") => GoalStatus::Active,
                Some("blocked") => GoalStatus::Blocked,
                _ => GoalStatus::Paused,
            };
            (status, value["reason"].as_str().map(String::from))
        }
        None => (
            GoalStatus::Paused,
            Some("The Claude goal review could not be completed.".into()),
        ),
    };
    Some(((goal, last_user, status, reason), usage))
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use serde_json::json;

    use super::{args, invoke, parse, usage};

    #[cfg(unix)]
    #[test]
    fn reviewer_process_returns_a_structured_verdict() {
        let mut command = Command::new("sh");
        command.args([
            "-c",
            r#"printf '%s' '{"structured_output":{"verdict":"continue","reason":"Tests remain"}}'"#,
            "mock",
        ]);
        let result = invoke(command, &args("session-id", "finish the work"), || false);
        assert_eq!(
            result.expect("review process").0.expect("review result")["reason"],
            "Tests remain"
        );
    }

    #[test]
    fn usage_records_reported_cost_without_replacing_the_main_context() {
        let output = json!({"usage":{"input_tokens":10,"output_tokens":3,"cache_read_input_tokens":40,"cache_creation_input_tokens":2},"total_cost_usd":0.000_125});
        let usage = usage(&output.to_string()).expect("usage");
        assert_eq!(
            (
                usage.input,
                usage.output,
                usage.cache_read,
                usage.cache_write
            ),
            (10, 3, 40, 2)
        );
        assert_eq!(usage.cost_micros, Some(125));
        assert_eq!(usage.context, 0);
    }

    #[test]
    fn forked_review_has_no_tools_or_session_writes() {
        let args = args("session-id", "finish the work");
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--resume", "session-id"])
        );
        assert!(args.windows(2).any(|pair| pair == ["--tools", ""]));
        assert!(args.contains(&"--fork-session".to_string()));
        assert!(args.contains(&"--no-session-persistence".to_string()));
        assert!(args.contains(&"--strict-mcp-config".to_string()));
        assert!(args.iter().any(|arg| arg.contains("finish the work")));
    }

    #[test]
    fn review_requires_a_valid_structured_verdict() {
        let output = json!({"structured_output":{"verdict":"continue","reason":"Tests remain"}});
        assert_eq!(
            parse(&output.to_string()).expect("valid review")["verdict"],
            "continue"
        );
        assert!(
            parse(&json!({"structured_output":{"verdict":"done","reason":""}}).to_string())
                .is_none()
        );
        assert!(
            parse(
                &json!({"is_error":true,"structured_output":{"verdict":"done","reason":"done"}})
                    .to_string()
            )
            .is_none()
        );
    }
}
