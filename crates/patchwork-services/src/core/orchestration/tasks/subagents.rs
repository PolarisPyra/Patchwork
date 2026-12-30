//! Subagents a turn starts: their own threads, and moving them to the background.

use crate::core::chats::{ChatExt, MessageExt};
use crate::core::system::Locked;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use crate::core::provider;
use crate::core::events::ChatEvent;
use crate::core::events::ChatEventEnvelope;
use crate::core::provider::AgentKind;
use crate::core::chats::{
    BackgroundTask, Chat, ChatParent, Message, MessageStatus, Role, TaskStatus, ToolCall,
};
use crate::core::system::{new_id, now_ms};
use crate::core::orchestration::turn::process::write_line;
use crate::core::orchestration::Runner;
use crate::core::orchestration::output::stream::publish;
use crate::core::orchestration::turn::start::assistant_message;
use crate::core::orchestration::turn::start::Turn;

/// Control requests waiting for the agent's answer, by request id.
pub(in crate::core::orchestration) type Controls = Arc<Mutex<HashMap<String, mpsc::Sender<()>>>>;

const TRANSCRIPT_POLL: Duration = Duration::from_millis(500);

const RESOLVE_POLL: Duration = Duration::from_millis(250);

const RESOLVE_TIMEOUT: Duration = Duration::from_secs(30);

const REPORT_SETTLE: Duration = Duration::from_secs(2);

/// An agy sub agent whose transcript grows no further for this long is taken to be done. A swarm
/// worker is not: it parks between wakes for as long as the swarm runs.
const TRANSCRIPT_IDLE: Duration = Duration::from_secs(10 * 60);

/// How long a steer waits for Claude to move its foreground subagents to the background.
pub(in crate::core::orchestration) const BACKGROUND_WAIT: Duration = Duration::from_secs(5);

impl Runner {
    /// Claude takes a steer by cancelling the calls it is running, and a subagent working in the
    /// foreground is one of them. Each is moved to the background first, where it keeps working
    /// and reports back when done; this waits for Claude to confirm, up to `BACKGROUND_WAIT`.
    pub(in crate::core::orchestration) fn background_subagents(
        &self,
        chat_id: &str,
        subagents: &[String],
    ) {
        let found = self
            .with_turn(chat_id, |turn| {
                (turn.agent == AgentKind::Claude && !turn.cancelled.load(Ordering::SeqCst))
                    .then(|| (Arc::clone(&turn.stdin), Arc::clone(&turn.controls)))
            })
            .flatten();
        let Some((stdin, controls)) = found else {
            return;
        };
        let answers: Vec<_> = subagents
            .iter()
            .filter_map(|tool_id| {
                let request_id = new_id();
                let (sent, answer) = mpsc::channel();
                controls.locked().insert(request_id.clone(), sent);
                let line = provider::claude::background_task(tool_id, &request_id);
                if write_line(&stdin, &line) {
                    return Some(answer);
                }
                // Nothing will answer a request that was never written.
                controls.locked().remove(&request_id);
                None
            })
            .collect();
        let deadline = Instant::now() + BACKGROUND_WAIT;
        for answer in answers {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = answer.recv_timeout(left);
        }
    }
}

pub(in crate::core::orchestration) struct SubagentChat {
    pub(in crate::core::orchestration) chat_id: String,
    pub(in crate::core::orchestration) message_id: String,
    pub(in crate::core::orchestration) description: String,
    pub(in crate::core::orchestration) prompt: Option<String>,
    pub(in crate::core::orchestration) started_at: u64,
    pub(in crate::core::orchestration) has_text: bool,
}

/// Opens a read-only chat for the subagent `tool` started, with its instructions as the
/// first message and an empty reply for its work. None when the call starts no subagent.
pub(in crate::core::orchestration) fn open_child(
    turn: &Turn,
    tool: &ToolCall,
) -> Option<SubagentChat> {
    let sub = tool.subagent.as_ref()?;
    let (project_id, parent_model, background, agent, access_mode) =
        turn.core.store.with_chat_as_held(&turn.chat_id, |p| {
            (
                p.project_id.clone(),
                p.model.clone(),
                p.background.clone(),
                p.agent,
                p.access_mode,
            )
        })?;
    let created_at = now_ms();
    let asked = Message {
        finished_at: Some(created_at),
        ..Message::new(
            Role::User,
            sub.prompt
                .clone()
                .unwrap_or_else(|| sub.description.clone()),
            MessageStatus::Complete,
        )
    };
    let reply = assistant_message();
    let message_id = reply.id.clone();
    let title = [&sub.description, &sub.kind]
        .into_iter()
        .find(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| "Subagent".into());
    let chat = Chat {
        project_id,
        model: sub.model.clone().or(parent_model),
        background,
        created_at,
        messages: vec![Arc::new(asked), Arc::new(reply)],
        parent: Some(ChatParent {
            chat_id: turn.chat_id.clone(),
            tool_id: tool.id.clone(),
        }),
        ..Chat::new(title, agent, access_mode)
    };
    if let Err(e) = turn.core.store.insert_chats(vec![chat.clone()]) {
        log::warn!(error:% = e; "failed to save a subagent's chat: {{error}}");
        return None;
    }
    let chat_id = chat.id.clone();
    turn.core.emit(ChatEventEnvelope {
        chat_id: chat_id.clone(),
        event: ChatEvent::ChatCreated { chat },
    });
    Some(SubagentChat {
        chat_id,
        message_id,
        description: if sub.description.is_empty() {
            sub.kind.clone()
        } else {
            sub.description.clone()
        },
        prompt: sub.prompt.clone(),
        started_at: tool.started_at.unwrap_or(created_at),
        has_text: false,
    })
}

/// Ends the reply in the chat of the subagent `tool_id` started, once that subagent is done.
pub(in crate::core::orchestration) fn finish_child(
    turn: &Turn,
    children: &mut HashMap<String, SubagentChat>,
    tool_id: &str,
    failed: bool,
) {
    let Some(child) = children.remove(tool_id) else {
        return;
    };
    let status = if failed {
        MessageStatus::Error
    } else {
        MessageStatus::Complete
    };
    publish(
        &turn.core,
        &child.chat_id,
        ChatEvent::TurnCompleted {
            message_id: child.message_id,
            status,
            error: None,
        },
    );
}

pub(in crate::core::orchestration) fn follow_agy_children(
    turn: &Turn,
    mut child: SubagentChat,
    mut transcripts: Vec<provider::antigravity::Transcript>,
    parent_tool: Option<(String, String, BackgroundTask)>,
    parent_tracker: Option<Arc<Mutex<provider::antigravity::ParentTranscriptTracker>>>,
) {
    let core = Arc::clone(&turn.core);
    let exited = Arc::clone(&turn.exited);
    let cancelled = Arc::clone(&turn.cancelled);
    let cancel_gen = Arc::clone(&turn.cancel_gen);
    let generation = cancel_gen.load(Ordering::SeqCst);
    let (spawn_kill_gen, spawn_stop_gen) = parent_tracker
        .as_ref()
        .map_or((0, 0), |tracker| tracker.locked().generations());
    let parent_chat_id = turn.chat_id.clone();
    let root = crate::core::system::ssh::here(&turn.root).to_string();
    let (chat_id, message_id) = (child.chat_id.clone(), child.message_id.clone());
    let fallback_parent = parent_tool.clone();
    let spawned = std::thread::Builder::new()
        .name("agy-subagents".into())
        .spawn(move || {
            let mut parent_tool = parent_tool;
            let mut spawn_error: Option<String> = None;
            let mut stopped_by_parent = false;
            let mut unresolved_timeout = false;

            if transcripts.is_empty() {
                if let Some(tracker) = &parent_tracker {
                    let resolve_started = Instant::now();
                    loop {
                        let was_cancelled = cancelled.load(Ordering::SeqCst)
                            || cancel_gen.load(Ordering::SeqCst) != generation;
                        if exited.load(Ordering::SeqCst) || was_cancelled {
                            break;
                        }
                        let claimed = {
                            let mut guard = tracker.locked();
                            guard.poll();
                            if guard.is_stopped(&[], spawn_kill_gen, spawn_stop_gen) {
                                stopped_by_parent = true;
                                None
                            } else {
                                guard.claim_spawn(&child.description, child.prompt.as_deref())
                            }
                        };
                        if stopped_by_parent {
                            break;
                        }
                        if let Some(claimed) = claimed {
                            if claimed.failed {
                                spawn_error = Some(
                                    claimed
                                        .error
                                        .unwrap_or_else(|| "Subagent failed to start.".into()),
                                );
                            } else {
                                transcripts = claimed.transcripts;
                                if let Some((_, _, task)) = &mut parent_tool {
                                    task.task_id = transcripts.first().map(|t| t.id().to_owned());
                                }
                            }
                            break;
                        }
                        if resolve_started.elapsed() >= RESOLVE_TIMEOUT {
                            unresolved_timeout = true;
                            break;
                        }
                        std::thread::sleep(RESOLVE_POLL);
                    }
                } else {
                    unresolved_timeout = true;
                }
            }

            let mut last_step = Instant::now();
            let mut reported_at: Option<Instant> = None;
            let mut all_reported = false;

            if !transcripts.is_empty() && spawn_error.is_none() && !stopped_by_parent {
                let child_ids: Vec<String> =
                    transcripts.iter().map(|t| t.id().to_owned()).collect();
                loop {
                    let was_cancelled = cancelled.load(Ordering::SeqCst)
                        || cancel_gen.load(Ordering::SeqCst) != generation;
                    let stopping = exited.load(Ordering::SeqCst) || was_cancelled;
                    for transcript in &mut transcripts {
                        for mut event in transcript.read_new(&child.message_id, &root) {
                            last_step = Instant::now();
                            if let ChatEvent::TextDelta { text, .. } = &mut event {
                                if child.has_text {
                                    text.insert_str(0, "\n\n");
                                }
                                child.has_text = true;
                            }
                            publish(&core, &child.chat_id, event);
                        }
                    }
                    let mut reports_ready = false;
                    if let Some(tracker) = &parent_tracker {
                        let mut guard = tracker.locked();
                        guard.poll();
                        if guard.is_stopped(&child_ids, spawn_kill_gen, spawn_stop_gen) {
                            stopped_by_parent = true;
                        } else {
                            reports_ready = transcripts.iter().all(|t| {
                                t.is_done()
                                    || (guard.child_report(t.id()).is_some() && !t.has_open_calls())
                            });
                        }
                    }
                    let done = transcripts
                        .iter()
                        .all(provider::antigravity::Transcript::is_done);
                    let reported_done = if reports_ready && !done {
                        let since = *reported_at.get_or_insert_with(Instant::now);
                        since.elapsed() >= REPORT_SETTLE
                    } else {
                        reported_at = None;
                        false
                    };
                    if reported_done {
                        all_reported = true;
                    }
                    let quiet = last_step.elapsed() > TRANSCRIPT_IDLE
                        && transcripts
                            .iter()
                            .all(provider::antigravity::Transcript::ends_when_quiet);
                    if done || reported_done || stopped_by_parent || stopping || quiet {
                        break;
                    }
                    std::thread::sleep(TRANSCRIPT_POLL);
                }
                for transcript in &mut transcripts {
                    for mut event in transcript.read_new(&child.message_id, &root) {
                        if let ChatEvent::TextDelta { text, .. } = &mut event {
                            if child.has_text {
                                text.insert_str(0, "\n\n");
                            }
                            child.has_text = true;
                        }
                        publish(&core, &child.chat_id, event);
                    }
                }
            }

            let failed = spawn_error.is_some()
                || transcripts
                    .iter()
                    .any(provider::antigravity::Transcript::has_failed);
            let killed = stopped_by_parent
                || transcripts
                    .iter()
                    .any(provider::antigravity::Transcript::is_killed);
            let was_cancelled =
                cancelled.load(Ordering::SeqCst) || cancel_gen.load(Ordering::SeqCst) != generation;
            let ended = all_reported
                || unresolved_timeout
                || (!transcripts.is_empty()
                    && transcripts
                        .iter()
                        .all(provider::antigravity::Transcript::has_ended));
            let reports_fallback: Vec<String> = if let Some(tracker) = &parent_tracker {
                let guard = tracker.locked();
                transcripts
                    .iter()
                    .filter_map(|t| {
                        t.final_output()
                            .map(String::from)
                            .or_else(|| guard.child_report(t.id()).map(String::from))
                    })
                    .collect()
            } else {
                transcripts
                    .iter()
                    .filter_map(provider::antigravity::Transcript::final_output)
                    .map(String::from)
                    .collect()
            };
            let combined_output = spawn_error
                .or_else(|| (!reports_fallback.is_empty()).then(|| reports_fallback.join("\n\n")));
            if !child.has_text
                && let Some(text) = combined_output.as_ref().filter(|t| !t.trim().is_empty())
            {
                publish(
                    &core,
                    &child.chat_id,
                    ChatEvent::TextDelta {
                        message_id: child.message_id.clone(),
                        text: text.clone(),
                    },
                );
            }
            let (status, error) = if failed {
                (MessageStatus::Error, combined_output.clone())
            } else if killed || was_cancelled {
                (MessageStatus::Cancelled, None)
            } else if ended {
                (MessageStatus::Complete, None)
            } else {
                (MessageStatus::Interrupted, None)
            };
            publish(
                &core,
                &child.chat_id,
                ChatEvent::TurnCompleted {
                    message_id: child.message_id,
                    status,
                    error,
                },
            );
            if let Some((parent_message_id, parent_tool_id, mut task)) = parent_tool {
                let task_status = match status {
                    MessageStatus::Complete => TaskStatus::Done,
                    MessageStatus::Error => TaskStatus::Failed,
                    _ => TaskStatus::Stopped,
                };
                let is_error = task_status != TaskStatus::Done;
                let tool_output = combined_output.or_else(|| match task_status {
                    TaskStatus::Failed => Some("Subagent failed.".into()),
                    TaskStatus::Stopped => Some("Subagent was stopped.".into()),
                    _ => None,
                });
                task.status = task_status;
                task.summary = tool_output
                    .as_deref()
                    .and_then(|o| o.lines().find(|l| !l.trim().is_empty()))
                    .map(|l| l.trim().to_owned());
                publish(
                    &core,
                    &parent_chat_id,
                    ChatEvent::ToolFinished {
                        message_id: parent_message_id.clone(),
                        tool_id: parent_tool_id,
                        is_error,
                        output: tool_output,
                    },
                );
                publish(
                    &core,
                    &parent_chat_id,
                    ChatEvent::BackgroundTaskEnded {
                        message_id: parent_message_id,
                        task,
                    },
                );
            }
        });
    if let Err(e) = spawned {
        log::warn!(error:% = e; "Could not follow agy's sub agents: {{error}}");
        publish(
            &turn.core,
            &chat_id,
            ChatEvent::TurnCompleted {
                message_id,
                status: MessageStatus::Error,
                error: Some("Patchwork could not read this agent's steps.".into()),
            },
        );
        if let Some((parent_message_id, parent_tool_id, mut task)) = fallback_parent {
            task.status = TaskStatus::Failed;
            publish(
                &turn.core,
                &turn.chat_id,
                ChatEvent::ToolFinished {
                    message_id: parent_message_id.clone(),
                    tool_id: parent_tool_id,
                    is_error: true,
                    output: Some("Patchwork could not read this agent's steps.".into()),
                },
            );
            publish(
                &turn.core,
                &turn.chat_id,
                ChatEvent::BackgroundTaskEnded {
                    message_id: parent_message_id,
                    task,
                },
            );
        }
    }
}
