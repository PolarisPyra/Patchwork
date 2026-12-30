//! Streaming agent output to the frontend, and saving events onto the stored chat.

use crate::core::chats::{MessageExt};
use std::sync::Arc;
use crate::core::Error;
use crate::core::Core;
use crate::core::events::ChatEvent;
use crate::core::events::ChatEventEnvelope;
use crate::core::vault::requests::SecretStatus;
use crate::core::chats::ApprovalStatus;
use crate::core::chats::Message;
use crate::core::chats::MessageStatus;
use crate::core::system::now_ms;
use crate::core::chats::Part;
use crate::core::chats::StepStatus;
use crate::core::chats::Chat;
use crate::core::orchestration::turn::start::Turn;

impl Turn {
    /// Streams a text delta to the frontend and adds it to the chat in memory, so a reload
    /// mid-reply shows all of it; `unsaved` marks it for one disk write later.
    pub(in crate::core::orchestration) fn stream_text(
        &self,
        event: ChatEvent,
        unsaved: &mut Unsaved,
    ) {
        self.save_thinking(unsaved);
        if let ChatEvent::TextDelta { .. } = &event {
            self.core
                .store
                .update_unsaved(&self.chat_id, |t| apply(t, &event));
            unsaved.text = true;
        }
        self.emit(event);
    }

    /// Streams reasoning like `stream_text`, keeping the in-memory store in sync so reloads
    /// mid-turn do not drop it; it is persisted to disk when it ends.
    pub(in crate::core::orchestration) fn stream_thinking(
        &self,
        event: ChatEvent,
        unsaved: &mut Unsaved,
    ) {
        self.save_only_text(unsaved);
        if let ChatEvent::Thinking { .. } = &event {
            self.core
                .store
                .update_unsaved(&self.chat_id, |t| apply(t, &event));
            unsaved.thinking = true;
        }
        self.emit(event);
    }

    pub(in crate::core::orchestration) fn emit(&self, event: ChatEvent) {
        self.core.emit(ChatEventEnvelope {
            chat_id: self.chat_id.clone(),
            event,
        });
    }

    /// Saves text and reasoning that were streamed but not yet stored.
    pub(in crate::core::orchestration) fn save_text(&self, unsaved: &mut Unsaved) {
        self.save_thinking(unsaved);
        self.save_only_text(unsaved);
    }

    /// Marks streamed text and reasoning unwritten without flushing while the reply is still
    /// unfinished; used right before `TurnCompleted`, which flushes the message synchronously.
    pub(in crate::core::orchestration) fn defer_text(&self, unsaved: &mut Unsaved) {
        let thinking = std::mem::take(&mut unsaved.thinking);
        let text = std::mem::take(&mut unsaved.text);
        if !thinking && !text {
            return;
        }
        self.core
            .store
            .update_message_deferred(&self.chat_id, &self.message_id, |chat| {
                if thinking
                    && let Some(msg) = chat
                        .messages
                        .iter_mut()
                        .find(|m| m.id == self.message_id)
                        .map(Arc::make_mut)
                {
                    end_thinking(msg);
                }
            });
    }

    /// Records settled turn-end file touches in one deferred store update (flushed by the
    /// immediately following `TurnCompleted`, or in one transaction if already finished) and
    /// emits `FileTouched` for each path.
    pub(in crate::core::orchestration) fn publish_deferred_files(&self, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        self.core
            .store
            .update_message_deferred(&self.chat_id, &self.message_id, |chat| {
                if let Some(msg) = chat
                    .messages
                    .iter_mut()
                    .find(|m| m.id == self.message_id)
                    .map(Arc::make_mut)
                {
                    for path in &paths {
                        if !msg.files.contains(path) {
                            msg.files.push(path.clone());
                        }
                    }
                }
            });
        for path in paths {
            self.emit(ChatEvent::FileTouched {
                message_id: self.message_id.clone(),
                path,
            });
        }
    }

    pub(in crate::core::orchestration) fn save_only_text(&self, unsaved: &mut Unsaved) {
        if !std::mem::take(&mut unsaved.text) {
            return;
        }
        self.core
            .store
            .update_message_later(&self.chat_id, &self.message_id, |_| {});
    }

    /// Saves the reasoning block that streamed and marks it ended.
    pub(in crate::core::orchestration) fn save_thinking(&self, unsaved: &mut Unsaved) {
        if !std::mem::take(&mut unsaved.thinking) {
            return;
        }
        self.core
            .store
            .update_message_later(&self.chat_id, &self.message_id, |chat| {
                if let Some(msg) = chat
                    .messages
                    .iter_mut()
                    .find(|m| m.id == self.message_id)
                    .map(Arc::make_mut)
                {
                    end_thinking(msg);
                }
            });
    }
}

/// Saves `event` onto the stored message, then streams it to the frontend.
pub(crate) fn publish(core: &Core, chat_id: &str, event: ChatEvent) {
    publish_inner(core, chat_id, event, None);
}

/// Saves `event` onto the stored message while coalescing unsaved streamed text/thinking on
/// `message_id` into the same store update when `event` persists that same message.
pub(in crate::core::orchestration) fn publish_coalesced(
    core: &Core,
    chat_id: &str,
    event: ChatEvent,
    message_id: &str,
    thinking: bool,
    text: bool,
) {
    publish_inner(
        core,
        chat_id,
        event,
        (thinking || text).then_some((message_id, thinking)),
    );
}

fn publish_inner(core: &Core, chat_id: &str, event: ChatEvent, coalesced: Option<(&str, bool)>) {
    let event = settle_late(core, chat_id, event);
    if matches!(
        event,
        ChatEvent::ApprovalRequested { .. }
            | ChatEvent::ApprovalResolved { .. }
            | ChatEvent::SecretResolved { .. }
            | ChatEvent::TurnCompleted { .. }
    ) {
        core.bump_approvals_version();
    }
    if let Err(e) = save_event(core, chat_id, &event, coalesced) {
        log::warn!(error:% = e; "failed to save agent event: {{error}}");
    }
    core.emit(ChatEventEnvelope {
        chat_id: chat_id.into(),
        event,
    });
}

/// Persists `TurnCompleted` (and optionally `unread = true` for top-level chats and clearing a
/// finished `agent-process:{chat_id}` note in the same SQLite transaction) before broadcasting
/// the event.
pub(crate) fn publish_turn_completed(
    core: &Core,
    chat_id: &str,
    message_id: &str,
    status: MessageStatus,
    error: Option<String>,
    mark_unread: bool,
    forget_pid: Option<u32>,
) {
    let event = ChatEvent::TurnCompleted {
        message_id: message_id.to_owned(),
        status,
        error,
    };
    core.bump_approvals_version();
    let unread = if mark_unread {
        crate::core::persistence::UnreadChange::Mark
    } else {
        crate::core::persistence::UnreadChange::Keep
    };
    let forget = forget_pid.map(|pid| {
        (
            crate::core::orchestration::turn::recovery::agent_key(chat_id),
            pid.to_string(),
        )
    });
    let state = forget
        .as_ref()
        .map_or(crate::core::persistence::StateChange::None, |(key, pid)| {
            crate::core::persistence::StateChange::ClearIfFirstLine(key, pid)
        });
    if let Err(e) = core
        .store
        .update_message_with_state(chat_id, message_id, unread, state, |t| apply(t, &event))
    {
        log::warn!(error:% = e; "failed to save agent event: {{error}}");
    }
    core.emit(ChatEventEnvelope {
        chat_id: chat_id.into(),
        event,
    });
}

/// A tool that starts after its reply has ended is settled as the end settles the others, rather
/// than left running. A late question stays open: the agent is waiting on it, and it can still be
/// answered.
fn settle_late(core: &Core, chat_id: &str, mut event: ChatEvent) -> ChatEvent {
    let ChatEvent::ToolStarted { message_id, tool } = &mut event else {
        return event;
    };
    // A swarm worker's call is the swarm's to show: it reads running again each time its worker
    // goes back to work, and the swarm ends it when the agent's process does. A reply that ends
    // while its workers are at work then still shows which of them are.
    if tool
        .id
        .starts_with(crate::core::provider::antigravity::SWARM_TASK_PREFIX)
    {
        return event;
    }
    let ended = core.store.with_chats(|chats| {
        chats
            .iter()
            .find(|t| t.id == chat_id)
            .and_then(|t| t.messages.iter().find(|m| m.id == *message_id))
            .filter(|m| m.finished_at.is_some())
            .map(|m| m.status)
    });
    if let Some(status) = ended {
        tool.status = if status == MessageStatus::Complete {
            StepStatus::Done
        } else {
            StepStatus::Error
        };
        tool.ended_at = Some(now_ms());
    }
    event
}

/// Streamed output not yet stored: whether text or reasoning is in memory only.
#[derive(Default)]
pub(in crate::core::orchestration) struct Unsaved {
    pub(in crate::core::orchestration) text: bool,
    pub(in crate::core::orchestration) thinking: bool,
}

#[derive(Clone, Copy)]
enum MessageSaveMode {
    Immediate,
    Batched,
    Deferred,
}

fn message_save_target(event: &ChatEvent) -> Option<(&str, MessageSaveMode)> {
    match event {
        // These come many to a reply, so they are written in batches.
        ChatEvent::TextDelta { message_id, .. }
        | ChatEvent::Thinking { message_id, .. }
        | ChatEvent::ToolStarted { message_id, .. }
        | ChatEvent::ToolFinished { message_id, .. }
        | ChatEvent::FileTouched { message_id, .. }
        | ChatEvent::PlanUpdated { message_id, .. }
        | ChatEvent::Usage { message_id, .. }
        | ChatEvent::Cursor { message_id, .. }
        | ChatEvent::BackgroundTaskUpdated { message_id, .. }
        | ChatEvent::Compacting { message_id } => Some((message_id, MessageSaveMode::Batched)),
        // Always followed immediately by `TurnCompleted` on active replies, while already-finished
        // steered segments flush right away.
        ChatEvent::TurnRecorded { message_id, .. } => Some((message_id, MessageSaveMode::Deferred)),
        ChatEvent::MessageStarted { message } | ChatEvent::MessageEdited { message } => {
            Some((&message.id, MessageSaveMode::Immediate))
        }
        ChatEvent::ApprovalRequested { message_id, .. }
        | ChatEvent::ApprovalResolved { message_id, .. }
        | ChatEvent::SecretResolved { message_id, .. }
        | ChatEvent::Compacted { message_id, .. }
        | ChatEvent::PlanProposed { message_id, .. }
        | ChatEvent::MessageCutOff { message_id }
        | ChatEvent::Refused { message_id, .. }
        | ChatEvent::BackgroundTaskStarted { message_id, .. }
        | ChatEvent::BackgroundTaskEnded { message_id, .. }
        | ChatEvent::ChecksRecorded { message_id, .. }
        | ChatEvent::TurnCompleted { message_id, .. } => {
            Some((message_id, MessageSaveMode::Immediate))
        }
        ChatEvent::MessageRemoved { .. }
        | ChatEvent::MessageQueued { .. }
        | ChatEvent::MessageSteered { .. }
        | ChatEvent::GoalUpdated { .. }
        | ChatEvent::SlashCommandsUpdated { .. }
        | ChatEvent::RoleChanged { .. }
        | ChatEvent::ModelChanged { .. }
        | ChatEvent::TitleUpdated { .. }
        | ChatEvent::Retrying { .. }
        | ChatEvent::Quiet { .. }
        | ChatEvent::ChatCreated { .. }
        | ChatEvent::ChatDeleted
        | ChatEvent::ChatAppsChanged
        | ChatEvent::OptionsChanged
        | ChatEvent::DraftChanged { .. } => None,
    }
}

/// Whether `event` persists `message_id` through a single-message store write, so unsaved
/// streamed text/thinking on `message_id` can be coalesced into the same write.
pub(in crate::core::orchestration) fn can_coalesce_unsaved(
    event: &ChatEvent,
    message_id: &str,
) -> bool {
    message_save_target(event).is_some_and(|(target, _)| target == message_id)
}

/// Applies `event` to the stored chat. Removing a message, or taking one in or out of the queue,
/// moves others, so that goes through `update_chat`; metadata-only events use
/// `try_update_chat_metadata` so light chats stay light; no-op events skip the store; every other
/// event changes at most one message in place.
fn save_event(
    core: &Core,
    chat_id: &str,
    event: &ChatEvent,
    coalesced: Option<(&str, bool)>,
) -> Result<(), Error> {
    if let Some((message_id, mode)) = message_save_target(event) {
        let same_message = coalesced.filter(|(id, _)| *id == message_id);
        let finish_thinking = same_message.is_some_and(|(_, thinking)| thinking);
        let mutate = |t: &mut Chat| {
            if finish_thinking
                && let Some(msg) = t
                    .messages
                    .iter_mut()
                    .find(|m| m.id == message_id)
                    .map(Arc::make_mut)
            {
                end_thinking(msg);
            }
            apply(t, event);
        };
        return match mode {
            MessageSaveMode::Batched => {
                core.store.update_message_later(chat_id, message_id, mutate);
                Ok(())
            }
            MessageSaveMode::Deferred => {
                core.store
                    .update_message_deferred(chat_id, message_id, mutate);
                Ok(())
            }
            MessageSaveMode::Immediate => {
                if same_message.is_some() {
                    core.store
                        .update_message_forced(chat_id, message_id, mutate)
                } else {
                    core.store.update_message(chat_id, message_id, mutate)
                }
            }
        };
    }
    match event {
        ChatEvent::MessageRemoved { .. }
        | ChatEvent::MessageQueued { .. }
        | ChatEvent::MessageSteered { .. } => core.store.update_chat(chat_id, |t| apply(t, event)),
        ChatEvent::GoalUpdated { .. }
        | ChatEvent::SlashCommandsUpdated { .. }
        | ChatEvent::RoleChanged { .. }
        | ChatEvent::ModelChanged { .. }
        | ChatEvent::TitleUpdated { .. } => core
            .store
            .try_update_chat_metadata(chat_id, |t| apply(t, event))
            .map(|_| ()),
        _ => Ok(()),
    }
}

/// Ends the reasoning block still streaming, if any, as the next step starts.
pub(in crate::core::orchestration) fn end_thinking(msg: &mut Message) {
    if let Some(Part::Thinking { ended_at, .. }) = msg.parts.last_mut() {
        ended_at.get_or_insert_with(now_ms);
    }
}

/// Marks the message `id` as waiting in the queue or not, and moves it to where that puts it.
///
/// A message leaving the queue goes to the end, below the replies that came while it waited, as
/// its own reply is added after it. One put back goes before the queued messages sent after it,
/// so the queue keeps its order. A message already as `queued` says stays where it is.
pub(in crate::core::orchestration) fn mark_queued(chat: &mut Chat, id: &str, queued: bool) {
    let Some(from) = chat.messages.iter().position(|m| m.id == id) else {
        return;
    };
    if chat.messages[from].queued == queued {
        return;
    }
    let mut message = chat.messages.remove(from);
    let to = if queued {
        chat.messages[..from]
            .iter()
            .position(|m| m.queued && m.created_at > message.created_at)
            .unwrap_or(from)
    } else {
        chat.messages.len()
    };
    Arc::make_mut(&mut message).queued = queued;
    chat.messages.insert(to, message);
}

pub(in crate::core::orchestration) fn apply(chat: &mut Chat, event: &ChatEvent) {
    match event {
        ChatEvent::MessageStarted { message } => {
            if !chat.messages.iter().any(|m| m.id == message.id) {
                chat.messages.push(Arc::new(message.clone()));
            }
            return;
        }
        ChatEvent::GoalUpdated { goal } => {
            chat.goal.clone_from(goal);
            return;
        }
        ChatEvent::SlashCommandsUpdated { commands } => {
            chat.slash_commands.clone_from(commands);
            return;
        }
        ChatEvent::RoleChanged { role } => {
            chat.role.clone_from(role);
            return;
        }
        ChatEvent::ModelChanged { model } => {
            chat.model.clone_from(model);
            return;
        }
        ChatEvent::TitleUpdated { title } => {
            chat.title.clone_from(title);
            return;
        }
        ChatEvent::MessageRemoved { message_id } => {
            chat.messages.retain(|m| m.id != *message_id);
            return;
        }
        ChatEvent::MessageEdited { message } => {
            if let Some(stored) = chat.messages.iter_mut().find(|m| m.id == message.id) {
                *stored = Arc::new(message.clone());
            }
            return;
        }
        ChatEvent::MessageQueued { message_id, queued } => mark_queued(chat, message_id, *queued),
        ChatEvent::MessageSteered { message_id } => mark_queued(chat, message_id, false),
        _ => {}
    }
    let Some(message_id) = event.message_id() else {
        return;
    };
    let Some(msg) = chat
        .messages
        .iter_mut()
        .find(|m| m.id == *message_id)
        .map(Arc::make_mut)
    else {
        return;
    };
    match event {
        ChatEvent::TextDelta { text, .. } => {
            msg.text.push_str(text);
            end_thinking(msg);
            match msg.parts.last_mut() {
                Some(Part::Text { text: last }) => last.push_str(text),
                None
                | Some(
                    Part::Thinking { .. }
                    | Part::Tool { .. }
                    | Part::Plan { .. }
                    | Part::Approval { .. }
                    | Part::Compaction { .. },
                ) => msg.parts.push(Part::Text { text: text.clone() }),
            }
        }
        ChatEvent::Thinking {
            text,
            started_at,
            ended_at,
            ..
        } => match msg.parts.last_mut() {
            Some(Part::Thinking {
                text: last,
                ended_at: None,
                ..
            }) => last.push_str(text),
            _ => msg.parts.push(Part::Thinking {
                text: text.clone(),
                started_at: started_at.unwrap_or_else(now_ms),
                ended_at: *ended_at,
            }),
        },
        // A call shown while its input was still streaming takes its full form in place.
        ChatEvent::ToolStarted { tool, .. } => {
            if let Some(shown) = msg.tools.iter_mut().find(|t| t.id == tool.id) {
                let shown = Arc::make_mut(shown);
                let started_at = shown.started_at;
                // The chat it opened is its own, whichever update says how it reads now: a
                // swarm worker's call is shown again each time its worker goes back to work.
                let child_chat_id = shown.child_chat_id.clone();
                // What it was read to say or make stays when an update comes without its input.
                let title = shown.title.take();
                *shown = tool.clone();
                shown.started_at = started_at.or(tool.started_at);
                shown.child_chat_id = shown.child_chat_id.clone().or(child_chat_id);
                shown.title = shown.title.take().or(title);
                return;
            }
            end_thinking(msg);
            msg.parts.push(Part::Tool {
                id: tool.id.clone(),
            });
            msg.tools.push(Arc::new(tool.clone()));
        }
        ChatEvent::ToolFinished {
            tool_id,
            is_error,
            output,
            ..
        } => {
            if let Some(tool) = msg.tools.iter_mut().find(|t| t.id == *tool_id) {
                let tool = Arc::make_mut(tool);
                if output.is_some() {
                    tool.output.clone_from(output);
                    tool.output_cut = false;
                }
                tool.ended_at = tool.ended_at.or_else(|| Some(now_ms()));
                // A message the agent sent with its tool is kept as words, which the transcript
                // shows as the reply's text even once the output is dropped from memory.
                if let Some(said) = output
                    .as_deref()
                    .and_then(|o| patchwork_domain::chats::said_by(&tool.name, &tool.summary, o))
                {
                    tool.title = Some(said);
                }
                if *is_error || tool.status != StepStatus::Error {
                    tool.status = if *is_error {
                        StepStatus::Error
                    } else {
                        StepStatus::Done
                    };
                }
            }
        }
        ChatEvent::PlanUpdated { steps, .. } => msg.plan.clone_from(steps),
        ChatEvent::Usage { usage, .. } => msg.usage = Some(*usage),
        ChatEvent::MessageQueued { queued, .. } => {
            // A message waiting in the queue was not taken by the agent, so it is not a steer.
            if *queued {
                msg.steer = false;
            }
        }
        ChatEvent::MessageSteered { .. } => msg.steer = true,
        ChatEvent::MessageCutOff { .. } => msg.cut_off = true,
        ChatEvent::Refused { refusal, .. } => msg.refusal = Some(refusal.clone()),
        ChatEvent::Cursor { cursor, .. } => msg.cursor = Some(cursor.clone()),
        ChatEvent::PlanProposed { text, .. } => {
            end_thinking(msg);
            msg.parts.push(Part::Plan { text: text.clone() });
        }
        // One line per compaction, however often the agent reports it is still at it.
        ChatEvent::Compacting { .. } => {
            end_thinking(msg);
            if !matches!(msg.parts.last(), Some(Part::Compaction { .. })) {
                msg.parts.push(Part::Compaction {
                    summary: None,
                    done: false,
                });
            }
        }
        ChatEvent::Compacted { summary, .. } => {
            if let Some(Part::Compaction {
                summary: last,
                done,
            }) = msg
                .parts
                .rfind_mut(|p| matches!(p, Part::Compaction { .. }))
            {
                if summary.is_some() {
                    last.clone_from(summary);
                }
                *done = true;
            }
        }
        // A task stays on its message once it ends, with its final status; the strip shows only
        // the ones still live.
        ChatEvent::BackgroundTaskStarted { task, .. }
        | ChatEvent::BackgroundTaskUpdated { task, .. }
        | ChatEvent::BackgroundTaskEnded { task, .. } => {
            match msg
                .background
                .iter_mut()
                .find(|t| t.tool_id == task.tool_id)
            {
                Some(listed) => *listed = task.clone(),
                None => msg.background.push(task.clone()),
            }
        }
        ChatEvent::FileTouched { path, .. } => {
            if !msg.files.contains(path) {
                msg.files.push(path.clone());
            }
        }
        ChatEvent::TurnRecorded { turn, .. } => msg.turn = Some(turn.clone()),
        ChatEvent::ChecksRecorded { checks, .. } => msg.checks = Some(checks.clone()),
        ChatEvent::ApprovalRequested { approval, .. } => {
            end_thinking(msg);
            msg.parts.push(Part::Approval {
                id: approval.id.clone(),
            });
            msg.approvals.push(approval.clone());
        }
        ChatEvent::ApprovalResolved {
            approval_id,
            allowed,
            answers,
            rule,
            auto,
            expired,
            ..
        } => {
            if let Some(approval) = msg.approvals.iter_mut().find(|a| a.id == *approval_id) {
                approval.answers.clone_from(answers);
                approval.rule.clone_from(rule);
                approval.auto = *auto;
                approval.status = if *expired {
                    ApprovalStatus::Expired
                } else if *allowed {
                    ApprovalStatus::Allowed
                } else {
                    ApprovalStatus::Denied
                };
            }
        }
        ChatEvent::SecretResolved {
            approval_id,
            status,
            ..
        } => {
            if let Some(approval) = msg.approvals.iter_mut().find(|a| a.id == *approval_id) {
                approval.status = if *status == SecretStatus::Saved {
                    ApprovalStatus::Allowed
                } else {
                    ApprovalStatus::Denied
                };
                if let Some(secret) = &mut approval.secret {
                    secret.status = *status;
                }
            }
        }
        ChatEvent::TurnCompleted { status, error, .. } => {
            end_thinking(msg);
            msg.status = *status;
            msg.error.clone_from(error);
            msg.finished_at = Some(now_ms());
            msg.hide_secrets();
            // Unanswered requests lapse with the turn, but for a question the next message
            // answers.
            msg.approvals
                .iter_mut()
                .filter(|a| a.status == ApprovalStatus::Pending && !a.by_message)
                .for_each(|approval| {
                    approval.status = ApprovalStatus::Expired;
                    if let Some(secret) = &mut approval.secret {
                        secret.status = SecretStatus::Cancelled;
                    }
                });
            // Nothing can still be running once the turn has ended, except a call whose
            // background task outlives the reply, such as a subagent: it is shown finished when
            // its task ends.
            let tool_end = if *status == MessageStatus::Complete {
                StepStatus::Done
            } else {
                StepStatus::Error
            };
            let background = &msg.background;
            msg.tools
                .iter_mut()
                .filter(|t| t.status == StepStatus::Running)
                .filter(|t| {
                    !background
                        .iter()
                        .any(|task| task.tool_id == t.id && task.status.is_live())
                })
                .for_each(|tool| {
                    let tool = Arc::make_mut(tool);
                    tool.status = tool_end;
                    tool.ended_at = Some(now_ms());
                });
            msg.plan
                .iter_mut()
                .filter(|s| s.status == StepStatus::Running)
                .for_each(|step| step.status = StepStatus::Pending);
        }
        ChatEvent::MessageStarted { .. }
        | ChatEvent::GoalUpdated { .. }
        | ChatEvent::Retrying { .. }
        | ChatEvent::Quiet { .. }
        | ChatEvent::SlashCommandsUpdated { .. }
        | ChatEvent::RoleChanged { .. }
        | ChatEvent::ModelChanged { .. }
        | ChatEvent::ChatCreated { .. }
        | ChatEvent::ChatDeleted
        | ChatEvent::TitleUpdated { .. }
        | ChatEvent::ChatAppsChanged
        | ChatEvent::OptionsChanged
        | ChatEvent::DraftChanged { .. }
        | ChatEvent::MessageRemoved { .. }
        | ChatEvent::MessageEdited { .. } => {}
    }
}
