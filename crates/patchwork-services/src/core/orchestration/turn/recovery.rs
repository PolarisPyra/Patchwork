//! What a new app session does with the goals and replies the last one left behind: goals are
//! dismissed or paused, and what a cut-off reply left running is ended, ready to be resumed:
//! the tasks and calls it listed, and the agent process itself when the app was killed.

use crate::core::chats::ApprovalStatus;
use crate::core::chats::CheckStatus;
use crate::core::chats::Goal;
use crate::core::chats::GoalStatus;
use crate::core::chats::MessageStatus;
use crate::core::chats::Role;
use crate::core::chats::StepStatus;
use crate::core::chats::TaskStatus;
use crate::core::orchestration::goal;
use crate::core::persistence::Store;
use crate::core::system::now_ms;
use crate::core::system::processes::{running, scope};
use crate::core::vault::requests::SecretStatus;
use crate::core::Error;
use std::sync::Arc;

/// The kinds of background task that are subagents: Claude's, and Codex's.
const SUBAGENT_TASKS: [&str; 2] = ["local_agent", "agent"];

struct ChatRecovery {
    id: String,
    finished_goal: Option<String>,
    remaining_goal: Option<Goal>,
    has_interrupted_reply: bool,
    child_cut_off: bool,
    waiting: Option<String>,
    needs_message_update: bool,
}

/// Finished goals remain visible for the session in which they ended. A new app session
/// dismisses them, including cached reports from the provider on its next run. Unfinished
/// goals survive, paused if their agent was interrupted by quitting. A reply the last session
/// cut off stays interrupted, for `resume_interrupted` to carry on, with the tasks and calls it
/// left running ended; a subagent's cut-off reply ends as stopped.
pub(crate) fn recover(store: &Store) -> Result<(), Error> {
    for key in store.state_keys("agent-process:") {
        if let Some(chat_id) = key.strip_prefix("agent-process:") {
            end_left_agent(store, chat_id);
        }
    }
    let plans: Vec<ChatRecovery> = store.with_chats(|chats| {
        chats
            .iter()
            .filter_map(|chat| {
                let finished_goal = chat
                    .goal
                    .as_ref()
                    .filter(|g| g.status == GoalStatus::Complete)
                    .map(goal::signature);
                let remaining_goal = chat
                    .goal
                    .as_ref()
                    .filter(|g| g.status != GoalStatus::Complete)
                    .cloned();
                // A subagent's chat ends with the turn that ran it: resuming that turn starts its own.
                let child_cut_off = chat.parent.is_some()
                    && chat
                        .messages
                        .iter()
                        .any(|m| m.status == MessageStatus::Interrupted);
                // A reply that ended while its subagents still worked was not the end of its turn: the
                // agent was waiting to hear from them, so the turn was cut off as much as a reply in
                // flight is.
                let waiting = chat
                    .messages
                    .iter()
                    .rfind(|m| !m.queued)
                    .filter(|_| chat.parent.is_none())
                    .filter(|m| m.role == Role::Assistant && m.status == MessageStatus::Complete)
                    .filter(|m| {
                        m.background.iter().any(|task| {
                            task.status.is_live() && SUBAGENT_TASKS.contains(&&*task.kind)
                        })
                    })
                    .map(|m| m.id.clone());
                // A check that was running when the app closed never finished, so it is not a pass.
                let checking = chat.messages.iter().any(|m| {
                    m.checks
                        .as_ref()
                        .is_some_and(|c| c.status == CheckStatus::Running)
                });
                // A task or a call still running when the app closed ended with the agent's process.
                let running = chat.messages.iter().any(|m| {
                    m.background.iter().any(|task| task.status.is_live())
                        || m.tools.iter().any(|t| t.status == StepStatus::Running)
                });
                let pending_approvals = chat.messages.iter().any(|m| {
                    m.approvals
                        .iter()
                        .any(|a| a.status == ApprovalStatus::Pending && !a.by_message)
                });
                let needs_message_update =
                    child_cut_off || waiting.is_some() || checking || running || pending_approvals;
                if finished_goal.is_none() && remaining_goal.is_none() && !needs_message_update {
                    return None;
                }
                let has_interrupted_reply =
                    remaining_goal.is_some() && chat.interrupted_reply().is_some();
                Some(ChatRecovery {
                    id: chat.id.clone(),
                    finished_goal,
                    remaining_goal,
                    has_interrupted_reply,
                    child_cut_off,
                    waiting,
                    needs_message_update,
                })
            })
            .collect()
    });
    if plans.is_empty() {
        return Ok(());
    }
    let cut_off_goals = plans
        .iter()
        .any(|p| p.remaining_goal.is_some())
        .then(|| store.goals_cut_off());
    for plan in plans {
        if let Some(signature) = &plan.finished_goal {
            store.dismiss_goal(&plan.id, signature)?;
        }
        let dismissed = plan
            .remaining_goal
            .as_ref()
            .is_some_and(|g| goal::is_dismissed(store, &plan.id, g));
        // A goal the last session was pursuing goes on when its turn is resumed.
        // The note is kept while a turn still waits to be resumed, however many launches pass.
        if let Some(g) = plan.remaining_goal.as_ref().filter(|_| !dismissed) {
            let cut_off = cut_off_goals
                .as_ref()
                .is_some_and(|ids| ids.contains(&plan.id));
            if cut_off || !plan.has_interrupted_reply {
                goal::note_cut_off(store, &plan.id, g, cut_off);
            }
        }
        let goal_active = plan
            .remaining_goal
            .as_ref()
            .is_some_and(|g| g.status == GoalStatus::Active);
        if dismissed || goal_active || plan.needs_message_update {
            store.update_chat(&plan.id, |t| {
                if dismissed {
                    t.goal = None;
                } else if let Some(goal) = t.goal.take_if(|g| g.status == GoalStatus::Active) {
                    t.goal = Some(goal.with_status(GoalStatus::Paused, now_ms()));
                }
                for message in &mut t.messages {
                    // Only a message with something to change is copied.
                    let stale = (plan.child_cut_off
                        && message.status == MessageStatus::Interrupted)
                        || plan.waiting.as_ref() == Some(&message.id)
                        || message.background.iter().any(|task| task.status.is_live())
                        || message
                            .tools
                            .iter()
                            .any(|t| t.status == StepStatus::Running)
                        || message
                            .approvals
                            .iter()
                            .any(|a| a.status == ApprovalStatus::Pending && !a.by_message)
                        || message
                            .checks
                            .as_ref()
                            .is_some_and(|c| c.status == CheckStatus::Running);
                    if !stale {
                        continue;
                    }
                    let message = Arc::make_mut(message);
                    if plan.child_cut_off && message.status == MessageStatus::Interrupted {
                        message.status = MessageStatus::Cancelled;
                    }
                    if plan.waiting.as_ref() == Some(&message.id) {
                        message.status = MessageStatus::Interrupted;
                    }
                    for task in &mut message.background {
                        if task.status.is_live() {
                            task.status = TaskStatus::Stopped;
                            task.cut_off = true;
                        }
                    }
                    for tool in &mut message.tools {
                        if tool.status == StepStatus::Running {
                            let tool = Arc::make_mut(tool);
                            tool.status = StepStatus::Error;
                            tool.ended_at = Some(now_ms());
                        }
                    }
                    for approval in &mut message.approvals {
                        if approval.status == ApprovalStatus::Pending && !approval.by_message {
                            approval.status = ApprovalStatus::Expired;
                            crate::core::orchestration::approvals::diagnostics::note_lapsed_crash();
                            if let Some(secret) = &mut approval.secret {
                                secret.status = SecretStatus::Cancelled;
                            }
                        }
                    }
                    if let Some(checks) = message
                        .checks
                        .as_mut()
                        .filter(|c| c.status == CheckStatus::Running)
                    {
                        checks.status = CheckStatus::NotRun;
                        checks.note =
                            Some("Patchwork closed while the checks were running.".into());
                    }
                }
            })?;
        }
    }
    Ok(())
}

/// The `app_state` key under which a chat's running agent process is noted.
fn agent_key(chat_id: &str) -> String {
    format!("agent-process:{chat_id}")
}

/// Notes the agent process a chat's turn runs in: its pid, when it started, its scope, and the
/// Patchwork that started it, by pid and start.
///
/// A Patchwork that is killed cannot stop its agents, and one keeps working until its next write
/// fails. The note lets the next launch end it first, so a resumed turn never runs beside it.
/// Nothing is noted where the process table cannot be read, since a pid alone may be reused.
/// The Patchwork is noted because the data can be copied, or opened by a second Patchwork, while
/// this one runs: to that one the note reads as an agent left behind, and it is this one's live
/// work.
pub(in crate::core::orchestration) fn note_agent(
    store: &Store,
    chat_id: &str,
    pid: u32,
    scope: Option<&str>,
) {
    let Some(process) = i32::try_from(pid).ok().and_then(running::find) else {
        return;
    };
    let owner = i32::try_from(std::process::id())
        .ok()
        .and_then(running::find)
        .map(|own| format!("{}\n{}", own.pid, own.started))
        .unwrap_or_default();
    let note = format!(
        "{pid}\n{}\n{}\n{owner}",
        process.started,
        scope.unwrap_or_default()
    );
    if let Err(e) = store.set_state(&agent_key(chat_id), &note) {
        log::warn!(error:% = e; "could not note a turn's agent process: {{error}}");
    }
}

/// Drops the note for the agent process `pid`, which has exited. A note a newer turn of the
/// chat has since written is left.
pub(in crate::core::orchestration) fn forget_agent(store: &Store, chat_id: &str, pid: u32) {
    let key = agent_key(chat_id);
    let noted = store.state(&key);
    if noted.is_some_and(|note| note.lines().next() == Some(&*pid.to_string()))
        && let Err(e) = store.clear_state(&key)
    {
        log::warn!(error:% = e; "could not drop a turn's agent process note: {{error}}");
    }
}

/// Ends the agent the last session left running for the chat, if it still runs, with
/// everything it started. Only a process that is still the one noted is ended: same pid, same
/// start time. An agent whose Patchwork still runs was not left behind, so it is left alone
/// with its note.
fn end_left_agent(store: &Store, chat_id: &str) {
    let key = agent_key(chat_id);
    let Some(note) = store.state(&key) else {
        return;
    };
    let mut lines = note.lines();
    let pid = lines.next().and_then(|pid| pid.parse::<u32>().ok());
    let started = lines.next();
    let scope = lines.next().filter(|unit| !unit.is_empty());
    let owner = lines.next().and_then(|pid| pid.parse::<i32>().ok());
    let owner_started = lines.next();
    if owner
        .and_then(running::find)
        .is_some_and(|own| Some(own.started.as_str()) == owner_started)
    {
        log::info!(
            chat = chat_id;
            "left the agent of {{chat}} running: the Patchwork that started it still runs"
        );
        return;
    }
    if let Some(pid) = pid.filter(|pid| *pid > 1 && *pid != std::process::id())
        && let Some(process) = i32::try_from(pid).ok().and_then(running::find)
        && Some(process.started.as_str()) == started
    {
        log::info!(
            pid, chat = chat_id;
            "ending agent {{pid}}, left running for {{chat}} when Patchwork was killed"
        );
        running::signal_process_group(pid, running::SIGKILL);
        if let Some(unit) = scope {
            scope::stop(unit);
        }
    }
    if let Err(e) = store.clear_state(&key) {
        log::warn!(error:% = e; "could not drop a turn's agent process note: {{error}}");
    }
}
