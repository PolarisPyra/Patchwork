//! A chat's `/goal`: what the app keeps about it, how turns pursue it, and stopping it.

use std::fmt::Write as _;
use std::sync::Arc;

use crate::core::{Error, Core};
use crate::core::persistence::Store;
use crate::core::system::now_ms;
use crate::core::chats::{ApprovalStatus, Chat, Goal, GoalStatus, MessageStatus};
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::orchestration::turn::start::Turn;
use crate::core::orchestration::turn::process::{write_line, write_to};
use crate::core::system::Locked;
use crate::core::provider::{self, GoalCommand, GoalRequest, ProviderKind, goal_command, goal_line};
pub use patchwork_domain::goal::{CONTINUE, Upkeep, is_goal_continuation, is_upkeep, upkeep};

pub(in crate::core::orchestration) mod claude_review;
pub(in crate::core::orchestration) mod transcript_review;

fn dismissal_key(chat_id: &str) -> String {
    format!("dismissed-goal:{chat_id}")
}

pub(crate) fn signature(goal: &Goal) -> String {
    format!("{}:{}", goal.started_at, goal.objective)
}

pub(crate) fn last_user_message(chat: &Chat) -> Option<String> {
    chat.messages
        .iter()
        .rev()
        .find(|message| {
            message.role == crate::core::chats::Role::User
                && !matches!(goal_command(&message.text), Some(GoalCommand::Show))
        })
        .map(|message| message.id.clone())
}

/// One word for `goal`'s durable phase, as `/goal` reports it.
pub(crate) fn phase(goal: &Goal) -> &'static str {
    match goal.status {
        GoalStatus::Active => "active",
        GoalStatus::Paused => "paused",
        GoalStatus::Stalled => "stalled",
        GoalStatus::Blocked => "blocked",
        GoalStatus::Complete => "complete",
    }
}

/// The commands that make sense from `goal`'s state, as the DeepSeek harness `/goal` lists them.
pub(crate) fn commands_hint(goal: &Goal) -> &'static str {
    match goal.status {
        GoalStatus::Active => "/goal edit <objective>, /goal pause, /goal clear",
        GoalStatus::Paused | GoalStatus::Stalled | GoalStatus::Blocked => {
            "/goal edit <objective>, /goal resume, /goal clear"
        }
        GoalStatus::Complete => "/goal <objective>, /goal clear",
    }
}

/// `goal` as DeepSeek's `/goal` reports it, under `title` ("Goal", "Goal created", ...). Mirrors
/// the DeepSeek harness `/goal` output: phase, blocker, objective, rounds, activation, and valid
/// next commands, with the time spent pursuing it.
pub(crate) fn report(title: &str, goal: &Goal) -> String {
    let mut text = format!("{title}\nStatus: {}", phase(goal));
    let reason = goal.review_reason.as_deref();
    if goal.status == GoalStatus::Blocked
        && let Some(reason) = reason
    {
        text.push_str("\nBlocker: ");
        text.push_str(reason);
    }
    let _ = write!(
        text,
        "\nObjective: {}\nRounds: {}\nActivation: {}\nTime: {} seconds",
        goal.objective,
        goal.checks.unwrap_or(0),
        if goal.status == GoalStatus::Active {
            "armed"
        } else {
            "disarmed"
        },
        goal.seconds_used(now_ms())
    );
    if goal.status != GoalStatus::Blocked
        && let Some(reason) = reason
    {
        text.push_str("\nLast review: ");
        text.push_str(reason);
    }
    text.push_str("\n\nCommands: ");
    text.push_str(commands_hint(goal));
    text
}

/// The goal as `/goal` on other agents reports it: its status, rounds, time, and last review.
pub(crate) fn status_text(goal: Option<&Goal>) -> String {
    let Some(goal) = goal else {
        return "No goal set".into();
    };
    let status = match goal.status {
        GoalStatus::Active => "Active",
        GoalStatus::Paused => "Paused",
        GoalStatus::Stalled => "Stalled",
        GoalStatus::Blocked => "Blocked",
        GoalStatus::Complete => "Complete",
    };
    let mut text = format!(
        "Goal: {}\nStatus: {status}\nTurns: {}\nTime: {} seconds",
        goal.objective,
        goal.checks.unwrap_or(0),
        goal.seconds_used(now_ms())
    );
    if let Some(reason) = &goal.review_reason {
        text.push_str("\nLast review: ");
        text.push_str(reason);
    }
    text
}

/// The goal as `/goal` on DeepSeek's API reports it, with the usage line when there is none.
pub(crate) fn deepseek_status_text(goal: Option<&Goal>) -> String {
    match goal {
        Some(goal) => report("Goal", goal),
        None => format!("No goal is currently set.\n{}", provider::GOAL_USAGE),
    }
}

/// Why `/goal edit` was refused: it needs a replacement objective.
pub(crate) fn invalid_edit_text() -> String {
    format!(
        "Goal editing requires a replacement objective.\n{}",
        provider::GOAL_USAGE
    )
}

/// Why `/goal edit`, `/goal pause`, or `/goal resume` was refused: there is no goal to act on.
pub(crate) fn missing_goal_text(action: &str) -> String {
    format!(
        "No goal is currently set; /goal {action} requires one. {}",
        provider::GOAL_USAGE
    )
}

/// Why `/goal <objective>` was refused: a goal that is not complete is already set.
pub(crate) fn already_set_text(goal: &Goal) -> String {
    format!(
        "A goal is already {}. Use /goal edit <objective> to change it or /goal clear before \
         replacing it.",
        phase(goal)
    )
}

/// The reply when `/goal clear` has no goal to clear.
pub(crate) const NOTHING_TO_CLEAR: &str = "No goal to clear.";

/// The reply when `/goal clear` clears the goal.
pub(crate) const CLEARED: &str = "Goal cleared.";

/// Why attachments were refused: they accompany only an objective.
pub(crate) const ATTACHMENTS: &str =
    "Attachments only accompany a goal objective: /goal <objective> or /goal edit <objective>.";

/// Why a `/goal` transition was refused: the goal is not in a state that allows it.
pub(crate) const INVALID_STATE: &str =
    "The goal command is not valid for the current state. Run /goal to view available commands.";

pub(crate) fn is_dismissed(store: &Store, chat_id: &str, goal: &Goal) -> bool {
    let dismissed = store.state(&dismissal_key(chat_id));
    dismissed.as_deref() == Some(signature(goal).as_str())
}

pub(crate) fn clear_dismissal(store: &Store, chat_id: &str) -> Result<(), Error> {
    store.set_state(&dismissal_key(chat_id), "")
}

/// The goal `/goal <objective>` sets. Restating the current goal keeps when it was set and the
/// time spent on it.
pub(crate) fn new_goal(current: Option<&Goal>, objective: &str) -> Goal {
    let now = now_ms();
    match current.filter(|g| g.objective == objective) {
        Some(goal) => Goal {
            checks: Some(0),
            review_reason: None,
            ..goal.clone().with_status(GoalStatus::Active, now)
        },
        None => Goal {
            started_at: now,
            objective: objective.to_string(),
            status: GoalStatus::Active,
            checks: Some(0),
            review_reason: None,
            time_used_seconds: None,
            active_since: None,
        },
    }
}

/// The goal `/goal <objective>` creates on DeepSeek's API: a fresh identity, active, with no
/// rounds yet.
pub(crate) fn fresh_goal(objective: &str) -> Goal {
    Goal {
        started_at: now_ms(),
        objective: objective.to_string(),
        status: GoalStatus::Active,
        checks: Some(0),
        review_reason: None,
        time_used_seconds: None,
        active_since: None,
    }
}

/// `goal` with its objective replaced: its phase, rounds, and timing stay as they are.
pub(crate) fn edited(goal: &Goal, objective: &str) -> Goal {
    Goal {
        objective: objective.to_string(),
        ..goal.clone()
    }
}

pub(crate) fn own_key(chat_id: &str) -> String {
    format!("claude-own-goal:{chat_id}")
}

pub(crate) fn own(store: &Store, chat_id: &str) -> Option<bool> {
    let mark = store.state(&own_key(chat_id)).filter(|m| !m.is_empty())?;
    Some(
        store
            .with_chat_as_held(chat_id, |chat| {
                chat.goal.as_ref().is_some_and(|goal| {
                    goal.status == GoalStatus::Active && signature(goal) == mark
                })
            })
            .unwrap_or(false),
    )
}

pub(crate) fn hand_to_own(store: &Store, chat_id: &str) {
    let Some(goal) = store
        .with_chat_as_held(chat_id, |chat| chat.goal.clone())
        .flatten()
    else {
        return;
    };
    if let Err(e) = store.set_state(&own_key(chat_id), &signature(&goal)) {
        log::warn!(error:% = e; "failed to note a goal handed to Claude: {{error}}");
    }
}

pub(crate) fn forget_own(store: &Store, chat_id: &str) {
    if store
        .state(&own_key(chat_id))
        .is_some_and(|m| !m.is_empty())
        && let Err(e) = store.set_state(&own_key(chat_id), "")
    {
        log::warn!(error:% = e; "failed to forget a goal handed to Claude: {{error}}");
    }
}

pub(crate) fn briefed(text: &str) -> String {
    match goal_command(text) {
        Some(GoalCommand::Set(objective)) => brief(objective),
        _ => text.to_string(),
    }
}

fn stall_key(chat_id: &str) -> String {
    format!("stalled-goal:{chat_id}")
}

pub(crate) fn question_pause_key(chat_id: &str) -> String {
    format!("question-paused-goal:{chat_id}")
}

pub(crate) fn question_paused(store: &Store, chat_id: &str, goal: &Goal) -> bool {
    store.state(&question_pause_key(chat_id)).as_deref() == Some(signature(goal).as_str())
}

pub(crate) fn clear_question_pause(store: &Store, chat_id: &str) -> Result<(), Error> {
    store.clear_state(&question_pause_key(chat_id))
}

pub(crate) fn stalled(store: &Store, chat_id: &str, goal: &Goal, idle: bool) -> bool {
    let key = stall_key(chat_id);
    let mark = signature(goal);
    let previous = store.state(&key).unwrap_or_default();
    let count = serde_json::from_str::<(String, u8)>(&previous)
        .ok()
        .filter(|(signature, _)| signature == &mark)
        .map_or(u8::from(previous == mark), |(_, count)| count);
    let count = if idle { count.saturating_add(1) } else { 0 };
    let note = if count > 0 && count < 3 {
        serde_json::json!((mark, count)).to_string()
    } else {
        String::new()
    };
    if previous != note
        && let Err(e) = store.set_state(&key, &note)
    {
        log::warn!(error:% = e; "failed to note a goal reply that used no tools: {{error}}");
    }
    count >= 3
}

pub(crate) fn reset_stall(store: &Store, chat_id: &str) -> Result<(), Error> {
    store.clear_state(&stall_key(chat_id))
}

fn cut_off_key(chat_id: &str) -> String {
    format!("cut-off-goal:{chat_id}")
}

/// Notes whether the chat's goal was being pursued when the last app session closed, which
/// paused it. Written at each launch for a chat with a goal and no turn waiting to be resumed,
/// so a note lasts only until its turn is resumed or the conversation moves on.
pub(crate) fn note_cut_off(store: &Store, chat_id: &str, goal: &Goal, cut_off: bool) {
    let note = if cut_off {
        signature(goal)
    } else {
        String::new()
    };
    if store.state(&cut_off_key(chat_id)).unwrap_or_default() != note
        && let Err(e) = store.set_state(&cut_off_key(chat_id), &note)
    {
        log::warn!(error:% = e; "failed to note a goal the app's closing cut off: {{error}}");
    }
}

/// Whether `goal` is the one the app's closing cut off, still paused by it, and forgets that:
/// the turn being resumed takes the goal up again, once.
pub(crate) fn take_cut_off(store: &Store, chat_id: &str, goal: &Goal) -> bool {
    let key = cut_off_key(chat_id);
    let cut_off = goal.status == GoalStatus::Paused
        && store.state(&key).as_deref() == Some(signature(goal).as_str());
    if cut_off && let Err(e) = store.set_state(&key, "") {
        log::warn!(error:% = e; "failed to forget a cut-off goal: {{error}}");
    }
    cut_off
}

/// What the agent is told to work toward `objective`.
fn brief(objective: &str) -> String {
    format!(
        "Work toward this goal until it is fully met:\n\n{objective}\n\n\
         After each of your replies, a separate reviewer reads the conversation and decides \
         whether the goal is met, and you are asked to continue until it is. The reviewer does \
         not run commands or read files, so show the evidence for each part of the goal in the \
         conversation, such as the commands you ran and their results. Saying the goal is met is \
         not evidence. Difficulty, uncertainty, incomplete work, and a failed attempt are not \
         blockers. Recheck a suspected blocker and pursue any independent work, and only when no \
         meaningful work can continue without user input or an external change, say exactly \
         what is needed."
    )
}

pub(crate) fn handed_over(objective: &str) -> String {
    format!("Work toward this goal until it is fully met:\n\n{objective}")
}

/// What carries the goal on after a reply that did not end it.
fn carry_on(goal: &Goal) -> String {
    let mut text = format!(
        "{CONTINUE}{}\n\n\
         Check the current state and continue any available work, showing the evidence for what \
         is done. Only when no meaningful work can continue without user input or an external \
         change, say exactly what is needed.",
        goal.objective,
    );
    if let Some(reason) = goal.review_reason.as_deref() {
        text.push_str("\n\nThe previous goal review gave this reason: ");
        text.push_str(&serde_json::json!(reason).to_string());
    }
    text
}

/// The text the agent gets for `text`: a `/goal` that sets or resumes the goal becomes its brief,
/// and any other message is unchanged.
pub(crate) fn agent_text(store: &Store, chat_id: &str, text: String) -> String {
    let (native_goals, goal) = store
        .with_chat_as_held(chat_id, |t| {
            (t.agent.capabilities().native_goals, t.goal.clone())
        })
        .unwrap_or((false, None));
    let native = native_goals || own(store, chat_id) == Some(true);
    match goal_command(&text) {
        Some(GoalCommand::Set(_)) if native => text,
        Some(GoalCommand::Set(objective)) => brief(objective),
        Some(GoalCommand::Resume) => goal.map_or(text, |g| {
            if native {
                format!("/goal {}", g.objective)
            } else {
                brief(&g.objective)
            }
        }),
        _ => text,
    }
}

pub(in crate::core::orchestration) fn native_keeps_up(turn: &Turn) -> bool {
    turn.core
        .store
        .with_chat_as_held(&turn.chat_id, |chat| {
            chat.goal
                .as_ref()
                .is_some_and(|g| g.status == GoalStatus::Active)
                && !has_pending_question(chat)
                && !turn.cancelled.load(std::sync::atomic::Ordering::SeqCst)
        })
        .unwrap_or(false)
}

pub(in crate::core::orchestration) fn pause_native(turn: &Turn, request: GoalRequest<'_>) -> bool {
    if !turn.agent.capabilities().native_goals {
        return false;
    }
    let active = turn
        .core
        .store
        .with_chat_as_held(&turn.chat_id, |t| {
            t.goal
                .as_ref()
                .is_some_and(|g| g.status == GoalStatus::Active)
        })
        .unwrap_or(false);
    if !active {
        return false;
    }
    turn.core.pause_goal(&turn.chat_id);
    if let Some(line) = turn
        .session_id
        .as_deref()
        .and_then(|session| goal_line(turn.agent, session, request))
    {
        return write_line(&turn.stdin, &line);
    }
    false
}

pub(in crate::core::orchestration) fn pause_native_for_question(turn: &Turn) -> bool {
    if !turn.agent.capabilities().native_goals {
        return false;
    }
    let Some(line) = turn
        .session_id
        .as_deref()
        .and_then(|session| goal_line(turn.agent, session, GoalRequest::PauseForQuestion))
    else {
        return false;
    };
    let mut paused = None;
    let key = question_pause_key(&turn.chat_id);
    let saved =
        turn.core
            .store
            .update_chat_with_state(&turn.chat_id, Some(&key), |chat, marker| {
                if has_pending_question(chat)
                    && let Some(goal) = chat
                        .goal
                        .as_ref()
                        .filter(|goal| goal.status == GoalStatus::Active)
                {
                    *marker = Some(signature(goal));
                    let next = goal.clone().with_status(GoalStatus::Paused, now_ms());
                    chat.goal = Some(next.clone());
                    paused = Some(next);
                }
            });
    if let Err(error) = saved {
        log::warn!(error:% = error; "failed to pause goal for question: {{error}}");
        return false;
    }
    let Some(goal) = paused else {
        return false;
    };
    turn.emit(ChatEvent::GoalUpdated { goal: Some(goal) });
    let mut stdin = turn.stdin.locked();
    write_to(&mut stdin, &line)
}

const UNREVIEWED: &str = "The goal review could not be completed.";

const LIMITED: &str = "The agent hit its usage limit.";

fn usage_limited(reply: &str) -> bool {
    reply.to_lowercase().lines().any(|line| {
        line.contains("you've hit your") && line.contains("limit") && line.contains("reset")
    })
}

fn native_status(status: &str) -> Option<GoalStatus> {
    match status {
        "complete" => Some(GoalStatus::Complete),
        "blocked" => Some(GoalStatus::Blocked),
        "paused" | "usageLimited" | "budgetLimited" => Some(GoalStatus::Paused),
        _ => None,
    }
}

fn matching_native_status(goal: &Goal, objective: &str, status: &str) -> Option<GoalStatus> {
    ((goal.objective == objective
        || crate::core::provider::codex::native_objective(&goal.objective) == objective)
        && (goal.status == GoalStatus::Active || status == "complete"))
        .then(|| native_status(status))
        .flatten()
}

pub(crate) fn has_pending_question(chat: &Chat) -> bool {
    chat.messages
        .iter()
        .flat_map(|message| &message.approvals)
        .any(|approval| {
            approval.by_message
                && approval.status == ApprovalStatus::Pending
                && !approval.questions.is_empty()
        })
}

pub(in crate::core::orchestration) fn native_update(turn: &Turn, objective: &str, status: &str) {
    let Some(goal) = turn
        .core
        .store
        .with_chat_as_held(&turn.chat_id, |chat| chat.goal.clone())
        .flatten()
    else {
        return;
    };
    if status == "paused" && question_paused(&turn.core.store, &turn.chat_id, &goal) {
        return;
    }
    let Some(status) = matching_native_status(&goal, objective, status) else {
        return;
    };
    if status == GoalStatus::Complete {
        match turn
            .core
            .store
            .dismiss_goal_matching(&turn.chat_id, &signature(&goal), Some(&goal))
        {
            Ok(true) => turn.emit(ChatEvent::GoalUpdated { goal: None }),
            Ok(false) => {}
            Err(error) => log::warn!(error:% = error; "failed to clear completed goal: {{error}}"),
        }
    } else {
        let saved = turn
            .core
            .store
            .try_update_chat_metadata(&turn.chat_id, |chat| {
                (chat.goal.as_ref() == Some(&goal)).then(|| {
                    let next = goal.with_status(status, now_ms());
                    chat.goal = Some(next.clone());
                    next
                })
            });
        match saved {
            Ok(Some(Some(goal))) => {
                turn.emit(ChatEvent::GoalUpdated { goal: Some(goal) });
            }
            Ok(_) => {}
            Err(error) => log::warn!(error:% = error; "failed to update native goal: {{error}}"),
        }
    }
}

/// Settles the goal once a turn ends, from how it ended and the line the last of its `replies`
/// ends with.
/// Returns whether the goal goes on in another turn.
pub(in crate::core::orchestration) fn settle(
    turn: &Turn,
    status: MessageStatus,
    cancelled: bool,
    replies: &[String],
    review: Option<&(Goal, Option<String>, GoalStatus, Option<String>)>,
) -> bool {
    // The stored goal is read again, since the user may have paused or cleared it meanwhile.
    let Some((goal, current_last_user, pending_question, last_reply_text, idle)) = turn
        .core
        .store
        .with_chat(&turn.chat_id, |chat| {
            let goal = chat
                .goal
                .clone()
                .filter(|g| g.status == GoalStatus::Active)?;
            let current_last_user = last_user_message(chat);
            let pending_question = has_pending_question(chat);
            let matched: Vec<_> = chat
                .messages
                .iter()
                .filter(|m| replies.contains(&m.id))
                .collect();
            let last_reply_text = matched.last().map(|m| m.text.clone()).unwrap_or_default();
            let idle = matched.iter().all(|m| m.tools.is_empty())
                && !chat.messages.iter().any(|message| message.queued);
            Some((
                goal,
                current_last_user,
                pending_question,
                last_reply_text,
                idle,
            ))
        })
        .flatten()
    else {
        return false;
    };
    if let Some((reviewed, last_user, _, _)) = review
        && (reviewed != &goal || current_last_user != *last_user)
    {
        return false;
    }
    if !cancelled && status == MessageStatus::Complete && pending_question {
        return false;
    }
    let mut reason = review.and_then(|(_, _, _, reason)| reason.clone());
    let next = if cancelled || status != MessageStatus::Complete {
        // Stopped, failed or killed: nothing pursues the goal, so it waits to be resumed.
        GoalStatus::Paused
    } else if turn.agent.capabilities().native_goals {
        if question_paused(&turn.core.store, &turn.chat_id, &goal) {
            GoalStatus::Active
        } else {
            GoalStatus::Paused
        }
    } else {
        let verdict = if usage_limited(&last_reply_text) {
            reason = Some(LIMITED.into());
            GoalStatus::Paused
        } else if let Some((_, _, status, _)) = review {
            *status
        } else {
            reason = Some(UNREVIEWED.into());
            GoalStatus::Paused
        };
        // A blocked verdict ends the loop at once: the review is told that difficulty and failed
        // attempts are not blockers, so a blocked answer means only the user can move it on.
        match verdict {
            GoalStatus::Active if stalled(&turn.core.store, &turn.chat_id, &goal, idle) => {
                GoalStatus::Stalled
            }
            verdict => verdict,
        }
    };
    let settled = Goal {
        checks: Some(goal.checks.unwrap_or(0) + 1),
        review_reason: reason,
        ..goal.clone().with_status(next, now_ms())
    };
    if next == GoalStatus::Complete {
        match turn.core.store.dismiss_goal_matching_review(
            &turn.chat_id,
            &signature(&goal),
            Some(&goal),
            review.map(|(_, last_user, _, _)| last_user),
        ) {
            Ok(true) => turn.emit(ChatEvent::GoalUpdated { goal: None }),
            Ok(false) => {}
            Err(error) => log::warn!(error:% = error; "failed to clear completed goal: {{error}}"),
        }
        return false;
    }
    match turn.core.store.set_goal_matching_review(
        &turn.chat_id,
        &goal,
        settled.clone(),
        review.map(|(_, last_user, _, _)| last_user),
    ) {
        Ok(true) => {
            if !cancelled && status == MessageStatus::Error {
                note_cut_off(&turn.core.store, &turn.chat_id, &settled, true);
            }
            turn.emit(ChatEvent::GoalUpdated {
                goal: Some(settled),
            });
            next == GoalStatus::Active
        }
        Ok(false) => false,
        Err(error) => {
            log::warn!(error:% = error; "failed to settle goal: {{error}}");
            false
        }
    }
}

/// Once the turn has ended, sends the messages queued meanwhile or, with none queued, the one
/// that carries the goal on.
pub(in crate::core::orchestration) fn carry_on_later(core: &Arc<Core>, chat_id: &str) {
    let core = Arc::clone(core);
    let chat_id = chat_id.to_string();
    std::thread::spawn(move || {
        let Some((has_queued, has_pending_q, active_goal)) =
            core.store.with_chat_as_held(&chat_id, |chat| {
                (
                    chat.messages.iter().any(|m| m.queued),
                    has_pending_question(chat),
                    chat.goal
                        .as_ref()
                        .filter(|g| g.status == GoalStatus::Active)
                        .cloned(),
                )
            })
        else {
            return;
        };
        let sent = if has_queued {
            core.resume_queued(&chat_id)
        } else if !has_pending_q && let Some(goal) = active_goal {
            core.send_message(chat_id, carry_on(&goal), vec![], false)
                .map(|_| ())
        } else {
            Ok(())
        };
        if let Err(e) = sent {
            log::warn!(error:% = e; "failed to carry the goal on: {{error}}");
        }
    });
}

impl Core {
    pub(crate) fn send_goal(&self, chat_id: &str, request: GoalRequest<'_>) -> Option<bool> {
        let (agent, session_id) = self
            .store
            .with_chat_as_held(chat_id, |chat| (chat.agent, chat.session_id.clone()))?;
        if !agent.capabilities().native_goals && own(&self.store, chat_id).is_none() {
            return None;
        }
        let line = goal_line(agent, session_id.as_deref()?, request)?;
        self.runner
            .with_turn(chat_id, |run| write_line(&run.stdin, &line))
    }

    /// Clears the goal. A reply still running finishes, and nothing carries the goal on after it.
    ///
    /// # Errors
    ///
    /// Returns an error when the goal's dismissal cannot be saved.
    pub fn stop_goal(self: &Arc<Self>, chat_id: &str) -> Result<(), Error> {
        let Some(goal) = self
            .store
            .with_chat_as_held(chat_id, |t| t.goal.clone())
            .flatten()
        else {
            return Ok(());
        };
        if self
            .store
            .dismiss_goal_matching(chat_id, &signature(&goal), Some(&goal))?
        {
            self.emit(ChatEventEnvelope {
                chat_id: chat_id.into(),
                event: ChatEvent::GoalUpdated { goal: None },
            });
        }
        Ok(())
    }

    /// Pauses the goal, returning it paused. A reply still running finishes, and nothing carries
    /// the goal on after it until it is resumed.
    pub(crate) fn pause_goal(self: &Arc<Self>, chat_id: &str) -> Option<Goal> {
        let key = question_pause_key(chat_id);
        let has_active_goal = self
            .store
            .with_chat_as_held(chat_id, |chat| {
                chat.goal
                    .as_ref()
                    .is_some_and(|goal| goal.status == GoalStatus::Active)
            })
            .unwrap_or(false);
        if !has_active_goal && self.store.state(&key).is_none() {
            return None;
        }
        let mut paused = None;
        let saved = self.store.change_metadata(chat_id, &[key], |chat| {
            if let Some(goal) = chat
                .goal
                .as_ref()
                .filter(|goal| goal.status == GoalStatus::Active)
            {
                let next = goal.clone().with_status(GoalStatus::Paused, now_ms());
                chat.goal = Some(next.clone());
                paused = Some(next);
            }
            Ok(())
        });
        match saved {
            Ok(_) => {
                if let Some(goal) = paused.clone() {
                    self.emit(ChatEventEnvelope {
                        chat_id: chat_id.into(),
                        event: ChatEvent::GoalUpdated { goal: Some(goal) },
                    });
                }
            }
            Err(error) => log::warn!(error:% = error; "failed to pause goal: {{error}}"),
        }
        paused
    }
}
