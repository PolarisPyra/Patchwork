//! Subagents a turn starts: their own threads, and moving them to the background.

// Rust guideline compliant 2026-11-23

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
use crate::core::chats::{Message, MessageStatus};
use crate::core::system::new_id;
use crate::core::system::now_ms;
use crate::core::chats::Role;
use crate::core::chats::Chat;
use crate::core::chats::ChatParent;
use crate::core::chats::ToolCall;
use crate::core::orchestration::turn::process::write_line;
use crate::core::orchestration::Runner;
use crate::core::orchestration::output::stream::publish;
use crate::core::orchestration::turn::start::assistant_message;
use crate::core::orchestration::turn::start::Turn;

/// Control requests waiting for the agent's answer, by request id.
pub(in crate::core::orchestration) type Controls = Arc<Mutex<HashMap<String, mpsc::Sender<()>>>>;

/// How often an agy sub agent's transcript is read for new steps.
const TRANSCRIPT_POLL: Duration = Duration::from_secs(1);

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

/// A subagent's own thread, which its frames stream into while it runs.
pub(in crate::core::orchestration) struct SubagentChat {
    pub(in crate::core::orchestration) chat_id: String,
    /// The reply its work streams into.
    pub(in crate::core::orchestration) message_id: String,
    pub(in crate::core::orchestration) has_text: bool,
}

/// Opens a read-only chat for the subagent `tool` started, with its instructions as the
/// first message and an empty reply for its work. None when the call starts no subagent.
pub(in crate::core::orchestration) fn open_child(
    turn: &Turn,
    tool: &ToolCall,
) -> Option<SubagentChat> {
    let sub = tool.subagent.as_ref()?;
    let parent = turn.core.store.chat(&turn.chat_id)?;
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
        project_id: parent.project_id,
        model: sub.model.clone().or(parent.model),
        background: parent.background,
        created_at,
        messages: vec![Arc::new(asked), Arc::new(reply)],
        parent: Some(ChatParent {
            chat_id: turn.chat_id.clone(),
            tool_id: tool.id.clone(),
        }),
        ..Chat::new(title, parent.agent, parent.access_mode)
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

/// Streams the steps of agy's sub agents or a swarm worker into `child`'s chat from their
/// `transcripts`, then ends it once each is done, the agent exited, or sub agents went quiet.
pub(in crate::core::orchestration) fn follow_agy_children(
    turn: &Turn,
    mut child: SubagentChat,
    mut transcripts: Vec<provider::antigravity::Transcript>,
) {
    let core = Arc::clone(&turn.core);
    let exited = Arc::clone(&turn.exited);
    let cancelled = Arc::clone(&turn.cancelled);
    let root = crate::core::system::ssh::here(&turn.root).to_string();
    let (chat_id, message_id) = (child.chat_id.clone(), child.message_id.clone());
    let spawned = std::thread::Builder::new()
        .name("agy-subagents".into())
        .spawn(move || {
            let mut last_step = Instant::now();
            loop {
                // A read after the agent exits picks up what it wrote last.
                let stopping = exited.load(Ordering::SeqCst);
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
                let done = transcripts
                    .iter()
                    .all(provider::antigravity::Transcript::is_done);
                let quiet = last_step.elapsed() > TRANSCRIPT_IDLE
                    && transcripts
                        .iter()
                        .all(provider::antigravity::Transcript::ends_when_quiet);
                if done || stopping || quiet {
                    break;
                }
                std::thread::sleep(TRANSCRIPT_POLL);
            }
            // A worker agy stopped partway through its turn was cut off, not finished: a swarm
            // worker parks between turns, so only a step that ends one shows its work is done.
            let ended = transcripts
                .iter()
                .all(provider::antigravity::Transcript::has_ended);
            let status = if ended {
                MessageStatus::Complete
            } else if cancelled.load(Ordering::SeqCst) {
                MessageStatus::Cancelled
            } else {
                MessageStatus::Interrupted
            };
            publish(
                &core,
                &child.chat_id,
                ChatEvent::TurnCompleted {
                    message_id: child.message_id,
                    status,
                    error: None,
                },
            );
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
    }
}
