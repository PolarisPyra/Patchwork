//! A chat's `/goal`: what the app keeps about it, how turns pursue it, and stopping it.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use crate::core::{Error, Core};
use crate::core::persistence::Store;
use crate::core::system::now_ms;
use crate::core::chats::{ApprovalStatus, Chat, Goal, GoalStatus, MessageStatus};
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::orchestration::turn::start::Turn;
use crate::core::orchestration::turn::process::write_line;
use crate::core::provider::{GoalCommand, GoalRequest, ProviderKind, goal_command, goal_line};
pub use patchwork_model::goal::{CONTINUE, Upkeep, is_goal_continuation, is_upkeep, upkeep};

fn dismissal_key(chat_id: &str) -> String {
    format!("dismissed-goal:{chat_id}")
}

pub(crate) fn signature(goal: &Goal) -> String {
    format!("{}:{}", goal.started_at, goal.objective)
}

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
            ..goal.clone().with_status(GoalStatus::Active, now)
        },
        None => Goal {
            started_at: now,
            objective: objective.to_string(),
            status: GoalStatus::Active,
            checks: Some(0),
            time_used_seconds: None,
            active_since: None,
        },
    }
}

fn stall_key(chat_id: &str) -> String {
    format!("stalled-goal:{chat_id}")
}

/// Whether `goal` is going nowhere: this reply, which used no tools when `idle`, is the second
/// such reply in a row. A reply that used tools starts the count again.
pub(crate) fn stalled(store: &Store, chat_id: &str, goal: &Goal, idle: bool) -> bool {
    let key = stall_key(chat_id);
    let mark = signature(goal);
    let before = store.state(&key).as_deref() == Some(mark.as_str());
    let note = if idle && !before { mark } else { String::new() };
    if store.state(&key).unwrap_or_default() != note
        && let Err(e) = store.set_state(&key, &note)
    {
        log::warn!(error:% = e; "failed to note a goal reply that used no tools: {{error}}");
    }
    idle && before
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

/// The line a reply ends with once the goal is met.
const MET: &str = "GOAL MET";

/// The start of the line a reply ends with when the goal cannot be met without the user.
const BLOCKED: &str = "GOAL BLOCKED";

/// What the agent is told to work toward `objective`, and how to say where it stands.
fn brief(objective: &str) -> String {
    format!(
        "Work toward this goal until it is fully met:\n\n{objective}\n\n\
         After each of your replies you are asked to continue, until a reply ends with a line \
         that reads {MET} once the goal is met and checked, or {BLOCKED}: and the reason when it \
         cannot be met without the user."
    )
}

/// What carries the goal on after a reply that did not end it.
fn carry_on(objective: &str) -> String {
    format!(
        "{CONTINUE}{objective}\n\n\
         End your reply with {MET} once it is met and checked, or {BLOCKED}: and the reason."
    )
}

/// The text the agent gets for `text`: a `/goal` that sets or resumes the goal becomes its brief,
/// and any other message is unchanged.
pub(crate) fn agent_text(store: &Store, chat_id: &str, text: String) -> String {
    let native = store
        .chat(chat_id)
        .is_some_and(|t| t.agent.capabilities().native_goals);
    match goal_command(&text) {
        Some(GoalCommand::Set(_)) if native => text,
        Some(GoalCommand::Set(objective)) => brief(objective),
        Some(GoalCommand::Resume) => store.chat(chat_id).and_then(|t| t.goal).map_or(text, |g| {
            if native {
                format!("/goal {}", g.objective)
            } else {
                brief(&g.objective)
            }
        }),
        _ => text,
    }
}

pub(crate) fn keeps_up(active: bool, question: bool, cancelled: bool) -> bool {
    active && !question && !cancelled
}

pub(in crate::core::orchestration) fn native_keeps_up(turn: &Turn) -> bool {
    turn.core.store.chat(&turn.chat_id).is_some_and(|chat| {
        keeps_up(
            chat.goal
                .as_ref()
                .is_some_and(|g| g.status == GoalStatus::Active),
            has_pending_question(&chat),
            turn.cancelled.load(std::sync::atomic::Ordering::SeqCst),
        )
    })
}

pub(in crate::core::orchestration) fn pause_native(turn: &Turn, request: GoalRequest<'_>) -> bool {
    if !turn.agent.capabilities().native_goals {
        return false;
    }
    let active = turn
        .core
        .store
        .chat(&turn.chat_id)
        .and_then(|t| t.goal)
        .is_some_and(|g| g.status == GoalStatus::Active);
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
    if turn.agent.capabilities().native_goals
        && turn
            .core
            .store
            .chat(&turn.chat_id)
            .is_some_and(|chat| has_pending_question(&chat))
    {
        return pause_native(turn, GoalRequest::PauseForQuestion);
    }
    false
}

/// Where a reply leaves the goal, from the line it ends with: met, blocked, or still active.
fn verdict(reply: &str) -> GoalStatus {
    let lower = reply.trim().to_lowercase();
    if lower.lines().any(|line| {
        let line = line.trim();
        line.contains("you've hit your") && line.contains("limit") && line.contains("reset")
    }) {
        return GoalStatus::Paused;
    }
    let last = reply
        .lines()
        .rev()
        .map(|line| line.trim().trim_matches(['*', '_', '`']).trim())
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if last.eq_ignore_ascii_case(MET) {
        GoalStatus::Complete
    } else if last
        .get(..BLOCKED.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(BLOCKED))
    {
        GoalStatus::Blocked
    } else {
        GoalStatus::Active
    }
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
    (goal.objective == objective && (goal.status == GoalStatus::Active || status == "complete"))
        .then(|| native_status(status))
        .flatten()
}

fn has_pending_question(chat: &Chat) -> bool {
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
        .chat(&turn.chat_id)
        .and_then(|chat| chat.goal)
    else {
        return;
    };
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
        let mut updated = None;
        let saved = turn.core.store.update_chat(&turn.chat_id, |chat| {
            if chat.goal.as_ref() == Some(&goal) {
                let next = goal.with_status(status, now_ms());
                chat.goal = Some(next.clone());
                updated = Some(next);
            }
        });
        match saved {
            Ok(()) => {
                if let Some(goal) = updated {
                    turn.emit(ChatEvent::GoalUpdated { goal: Some(goal) });
                }
            }
            Err(error) => log::warn!(error:% = error; "failed to update native goal: {{error}}"),
        }
    }
}

/// Settles the goal once a turn ends, from how it ended and the line the last of its `replies`
/// ends with. A goal whose replies twice in a row used no tools is going nowhere, so it pauses.
/// Returns whether the goal goes on in another turn.
pub(in crate::core::orchestration) fn settle(
    turn: &Turn,
    status: MessageStatus,
    cancelled: bool,
    replies: &[String],
) -> bool {
    // The stored goal is read again, since the user may have paused or cleared it meanwhile.
    let chat = turn.core.store.chat(&turn.chat_id);
    let Some(goal) = chat
        .as_ref()
        .and_then(|t| t.goal.clone())
        .filter(|g| g.status == GoalStatus::Active)
    else {
        return false;
    };
    if !cancelled
        && status == MessageStatus::Complete
        && chat.as_ref().is_some_and(has_pending_question)
    {
        return false;
    }
    let next =
        if cancelled || status != MessageStatus::Complete || turn.agent.capabilities().native_goals
        {
            // Stopped, failed or killed: nothing pursues the goal, so it waits to be resumed.
            GoalStatus::Paused
        } else {
            let replies: Vec<_> = chat
                .as_ref()
                .map(|t| {
                    t.messages
                        .iter()
                        .filter(|m| replies.contains(&m.id))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            let last = replies.last().map(|m| m.text.as_str()).unwrap_or_default();
            let idle = replies.iter().all(|m| m.tools.is_empty());
            match verdict(last) {
                GoalStatus::Active if stalled(&turn.core.store, &turn.chat_id, &goal, idle) => {
                    GoalStatus::Stalled
                }
                verdict => verdict,
            }
        };
    let settled = Goal {
        checks: Some(goal.checks.unwrap_or(0) + 1),
        ..goal.clone().with_status(next, now_ms())
    };
    if next == GoalStatus::Complete {
        match turn
            .core
            .store
            .dismiss_goal_matching(&turn.chat_id, &signature(&goal), Some(&goal))
        {
            Ok(true) => turn.emit(ChatEvent::GoalUpdated { goal: None }),
            Ok(false) => {}
            Err(error) => log::warn!(error:% = error; "failed to clear completed goal: {{error}}"),
        }
        return false;
    }
    let mut changed = false;
    match turn.core.store.update_chat(&turn.chat_id, |chat| {
        if chat.goal.as_ref() == Some(&goal) {
            chat.goal = Some(settled.clone());
            changed = true;
        }
    }) {
        Ok(()) if changed => {
            turn.emit(ChatEvent::GoalUpdated {
                goal: Some(settled),
            });
            next == GoalStatus::Active
        }
        Ok(()) => false,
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
        let Some(chat) = core.store.chat(&chat_id) else {
            return;
        };
        let sent = if chat.messages.iter().any(|m| m.queued) {
            core.resume_queued(&chat_id)
        } else if !has_pending_question(&chat)
            && let Some(goal) = chat.goal.filter(|g| g.status == GoalStatus::Active)
        {
            core.send_message(chat_id, carry_on(&goal.objective), vec![], false)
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
        let chat = self.store.chat(chat_id)?;
        let line = goal_line(chat.agent, chat.session_id.as_deref()?, request)?;
        self.runner
            .with_turn(chat_id, |run| write_line(&run.stdin, &line))
    }

    /// Clears the goal. A reply still running finishes, and nothing carries the goal on after it.
    ///
    /// # Errors
    ///
    /// Returns an error when the goal's dismissal cannot be saved.
    pub fn stop_goal(self: &Arc<Self>, chat_id: &str) -> Result<(), Error> {
        let Some(goal) = self.store.chat(chat_id).and_then(|t| t.goal) else {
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

    /// Pauses the goal. A reply still running finishes, and nothing carries the goal on after it
    /// until it is resumed.
    pub(crate) fn pause_goal(self: &Arc<Self>, chat_id: &str) {
        let Some(goal) = self
            .store
            .chat(chat_id)
            .and_then(|t| t.goal)
            .filter(|g| g.status == GoalStatus::Active)
        else {
            return;
        };
        let mut paused = None;
        let saved = self.store.update_chat(chat_id, |chat| {
            if chat.goal.as_ref() == Some(&goal) {
                let next = goal.with_status(GoalStatus::Paused, now_ms());
                chat.goal = Some(next.clone());
                paused = Some(next);
            }
        });
        match saved {
            Ok(()) => {
                if let Some(goal) = paused {
                    self.emit(ChatEventEnvelope {
                        chat_id: chat_id.into(),
                        event: ChatEvent::GoalUpdated { goal: Some(goal) },
                    });
                }
            }
            Err(error) => log::warn!(error:% = error; "failed to pause goal: {{error}}"),
        }
    }
}

#[cfg(test)]
mod limit_tests {
    use std::sync::Arc;

    use super::{
        GoalStatus, has_pending_question, matching_native_status, native_status, new_goal, verdict,
    };
    use crate::core::chats::{ChatExt, MessageExt};
    use crate::core::chats::{
        AccessMode, Approval, ApprovalStatus, Chat, Message, MessageStatus, Question, Role,
    };
    use crate::core::provider::AgentKind;

    #[test]
    fn pending_question_prevents_goal_continuation_until_answered() {
        let mut chat = Chat::new("test".into(), AgentKind::Codex, AccessMode::FullAccess);
        let mut message = Message::new(Role::Assistant, String::new(), MessageStatus::Complete);
        let mut approval: Approval = serde_json::from_value(serde_json::json!({
            "id": "question", "title": "Choose", "detail": "", "status": "pending",
            "byMessage": true
        }))
        .expect("valid approval");
        approval.questions.push(Question {
            id: "choice".into(),
            header: "Choice".into(),
            question: "Which?".into(),
            options: vec![],
            multi_select: false,
        });
        message.approvals.push(approval);
        chat.messages.push(Arc::new(message));
        assert!(has_pending_question(&chat));
        Arc::make_mut(&mut chat.messages[0]).approvals[0].status = ApprovalStatus::Allowed;
        assert!(!has_pending_question(&chat));
    }

    #[test]
    fn native_completion_clears_a_matching_paused_goal() {
        let goal = new_goal(None, "first");
        assert_eq!(matching_native_status(&goal, "other", "complete"), None);
        assert_eq!(
            matching_native_status(&goal, "first", "complete"),
            Some(GoalStatus::Complete)
        );
        let started = goal.started_at;
        let paused = goal.with_status(GoalStatus::Paused, started);
        assert_eq!(
            matching_native_status(&paused, "first", "complete"),
            Some(GoalStatus::Complete)
        );
        assert_eq!(matching_native_status(&paused, "first", "blocked"), None);
    }

    #[test]
    fn native_terminal_states_are_mapped() {
        assert_eq!(native_status("complete"), Some(GoalStatus::Complete));
        assert_eq!(native_status("blocked"), Some(GoalStatus::Blocked));
        assert_eq!(native_status("usageLimited"), Some(GoalStatus::Paused));
        assert_eq!(native_status("budgetLimited"), Some(GoalStatus::Paused));
        assert_eq!(native_status("active"), None);
    }

    #[test]
    fn native_goal_keeps_the_process_only_while_active_and_unanswered() {
        assert!(super::keeps_up(true, false, false));
        assert!(!super::keeps_up(true, true, false));
        assert!(!super::keeps_up(false, false, false));
        assert!(!super::keeps_up(true, false, true));
    }

    #[test]
    fn usage_limit_notice_pauses_goal() {
        assert_eq!(
            verdict("You've hit your 5-hour limit · resets 12:20am"),
            GoalStatus::Paused
        );
        assert_eq!(
            verdict("Working on the usage limit reset handling."),
            GoalStatus::Active
        );
    }

    #[test]
    fn reply_end_does_not_complete_an_unfinished_goal() {
        assert_eq!(
            verdict("Made progress. More work remains."),
            GoalStatus::Active
        );
        assert_eq!(verdict("Work checked.\nGOAL MET"), GoalStatus::Complete);
        assert_eq!(
            verdict("GOAL BLOCKED: Need user input"),
            GoalStatus::Blocked
        );
    }
}
