//! The core's chats and messages in the shapes the protocol has.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use patchwork_domain::chats::{ToolCard, image_media_type};
use patchwork_protocol::chats as client;
use patchwork_protocol::messages::{self as wire, ApprovalState, PlanStepStatus, ToolImage, ToolStatus};
use serde_json::Value;

use crate::core::Core;
use crate::core::chats::{
    ApprovalStatus, Chat, GoalStatus, Message, MessageStatus, Part, StepStatus, TaskStatus,
};
use crate::core::provider::AgentKind;

/// An agent's id as the web client has it: its serde name.
pub(super) fn agent_id(agent: AgentKind) -> String {
    match serde_json::to_value(agent) {
        Ok(Value::String(id)) => id,
        _ => String::new(),
    }
}

/// A chat as the web client's `Chat` type has it.
pub(super) fn client_chat(core: &Core, chat: &Chat) -> client::Chat {
    with_draft(core, client_chat_as(chat, core.turn_live(&chat.id)))
}

/// `chat` with its unsent composer text and the chats that text brings in.
pub(super) fn with_draft(core: &Core, chat: client::Chat) -> client::Chat {
    let (draft, draft_mentions) = core.chat_draft_and_mentions(&chat.id);
    client::Chat {
        draft,
        draft_mentions,
        ..chat
    }
}

/// A chat as the web client's `Chat` type has it, its turn `running` or not, without its draft.
pub(super) fn client_chat_as(chat: &Chat, running: bool) -> client::Chat {
    client::Chat {
        id: chat.id.clone(),
        project_id: chat.project_id.clone(),
        folder_id: chat.folder_id.clone(),
        title: chat.title.clone(),
        agent: agent_id(chat.agent),
        model: chat.model.clone(),
        access_mode: chat.access_mode,
        session_id: chat.session_id.clone(),
        effort: chat.effort.clone(),
        status: chat.client_status(running),
        position: chat.position,
        created_at: chat.created_at,
        updated_at: crate::core::chats::tools::last_active(chat),
        archived_at: chat.archived_at,
        pinned: chat.pinned,
        goal_running: chat
            .goal
            .as_ref()
            .is_some_and(|goal| goal.status == GoalStatus::Active),
        unread: chat.unread,
        draft: None,
        draft_mentions: Vec::new(),
    }
}

/// A message as the web client's `Message` type has it, with the outputs of its newest tool
/// calls, as many as [`MESSAGE_OUTPUTS`] holds.
pub(super) fn client_message(chat_id: &str, m: &Message) -> wire::Message {
    let mut left = MESSAGE_OUTPUTS;
    client_message_within(chat_id, m, &mut left)
}

/// A chat's messages as the web client has them. The newest tool calls keep their outputs, as
/// many as [`LIST_OUTPUTS`] holds, so a chat with thousands of calls still answers in a few
/// megabytes.
pub(super) fn client_messages(chat_id: &str, messages: &[Arc<Message>]) -> Vec<wire::Message> {
    let mut left = LIST_OUTPUTS;
    let mut listed: Vec<wire::Message> = messages
        .iter()
        .rev()
        .map(|m| {
            let allowed = left.min(MESSAGE_OUTPUTS);
            let mut unspent = allowed;
            let message = client_message_within(chat_id, m, &mut unspent);
            left -= allowed - unspent;
            message
        })
        .collect();
    listed.reverse();
    listed
}

/// Converts a chronological slice of messages into a bounded [`wire::MessagePage`] under
/// `max_bytes`. Always includes at least the newest message in the slice so a single large
/// message never stalls paging.
pub(super) fn client_messages_page(
    chat_id: &str,
    messages: &[Arc<Message>],
    has_more_stored: bool,
    requested_before: bool,
    max_bytes: usize,
) -> wire::MessagePage {
    let mut output_budget = LIST_OUTPUTS.min(max_bytes / 2).max(64 * 1024);
    let mut used_bytes = 0usize;
    let mut listed = Vec::with_capacity(messages.len());
    let mut trimmed_by_budget = false;

    for m in messages.iter().rev() {
        let allowed = output_budget.min(MESSAGE_OUTPUTS);
        let mut unspent = allowed;
        let wire_msg = client_message_within(chat_id, m, &mut unspent);
        let est = estimate_wire_message_bytes(&wire_msg);
        if !listed.is_empty() && used_bytes.saturating_add(est) > max_bytes {
            trimmed_by_budget = true;
            break;
        }
        output_budget -= allowed - unspent;
        used_bytes = used_bytes.saturating_add(est);
        listed.push(wire_msg);
    }
    listed.reverse();

    let has_more = has_more_stored || trimmed_by_budget;
    let next_before_id = has_more
        .then(|| listed.first().map(|m| m.id.clone()))
        .flatten();
    let partial = has_more || requested_before;
    wire::MessagePage {
        messages: listed,
        has_more,
        next_before_id,
        partial,
    }
}

fn estimate_wire_message_bytes(message: &wire::Message) -> usize {
    let mut bytes = 192 + message.id.len() + message.chat_id.len();
    for file in &message.files {
        bytes += file.len() + 4;
    }
    for att in &message.attachments {
        bytes += att.len() + 4;
    }
    for part in &message.parts {
        bytes += match part {
            wire::Part::Text { text }
            | wire::Part::Reasoning { text }
            | wire::Part::Error { text } => text.len() + 32,
            wire::Part::Tool {
                id,
                name,
                summary,
                output,
                image,
                ..
            } => {
                let image_bytes = image.as_ref().map_or(0, |img| {
                    img.name.len() + img.title.len() + img.caption.len() + 32
                });
                id.len() + name.len() + summary.len() + output.len() + image_bytes + 96
            }
            wire::Part::Approval {
                id,
                title,
                detail,
                questions,
                answers,
                ..
            } => {
                let q_len: usize = questions
                    .iter()
                    .map(|q| {
                        q.id.len()
                            + q.header.len()
                            + q.question.len()
                            + q.options
                                .iter()
                                .map(|o| o.label.len() + o.description.len())
                                .sum::<usize>()
                    })
                    .sum();
                let a_len: usize = answers
                    .iter()
                    .map(|(k, v)| k.len() + v.iter().map(String::len).sum::<usize>())
                    .sum();
                id.len() + title.len() + detail.len() + q_len + a_len + 96
            }
            wire::Part::Plan { steps } => steps.iter().map(|s| s.text.len() + 32).sum::<usize>(),
            wire::Part::Unknown { kind } => kind.len() + 24,
        };
    }
    bytes
}

/// A message as the web client has it, its tool outputs taking no more than `left` bytes,
/// which is brought down by what they took.
fn client_message_within(chat_id: &str, m: &Message, left: &mut usize) -> wire::Message {
    let status = if m.queued {
        wire::MessageStatus::Queued
    } else {
        match m.status {
            MessageStatus::Streaming => wire::MessageStatus::Streaming,
            MessageStatus::Complete => wire::MessageStatus::Complete,
            MessageStatus::Error => wire::MessageStatus::Failed,
            MessageStatus::Cancelled | MessageStatus::Interrupted => wire::MessageStatus::Stopped,
        }
    };
    wire::Message {
        id: m.id.clone(),
        chat_id: chat_id.to_string(),
        role: m.role,
        parts: parts(m, left),
        status,
        files: m.files.clone(),
        attachments: m.attachments.iter().map(|a| a.name.clone()).collect(),
        created_at: m.created_at,
        ended_at: m.finished_at,
        usage: m.usage.map(|u| wire::Usage {
            input: u.input,
            output: u.output,
            cache_read: u.cache_read,
            cache_write: u.cache_write,
            context: u.context,
            window: u.context_window,
        }),
        interrupted: m.status == MessageStatus::Interrupted,
        background: m
            .background
            .iter()
            .filter(|task| task.status.is_live())
            .map(|task| wire::BackgroundTask {
                description: task.description.clone(),
                summary: task.summary.clone(),
                started_at: task.started_at,
                waiting: task.status == TaskStatus::Waiting,
            })
            .collect(),
    }
}

const OUTPUT_MAX: usize = 4000;

/// The most bytes of tool output one message is sent with.
const MESSAGE_OUTPUTS: usize = 256 * 1024;

/// The most bytes of tool output a chat's messages are listed with.
const LIST_OUTPUTS: usize = 512 * 1024;

fn clip_output(output: &str) -> String {
    let trimmed = output.trim();
    if trimmed.len() <= OUTPUT_MAX {
        return trimmed.to_owned();
    }
    let end = (0..=OUTPUT_MAX)
        .rev()
        .find(|&i| trimmed.is_char_boundary(i))
        .unwrap_or(0);
    format!("{}…", &trimmed[..end])
}

/// Extracts previewable image metadata from a finished tool call's [`ToolCard`] output,
/// before any wire output clipping or byte-budget dropping. Never exposes desktop file paths.
fn tool_image(t: &crate::core::chats::ToolCall) -> Option<ToolImage> {
    if t.status != StepStatus::Done {
        return None;
    }
    let card = ToolCard::parse(t.output.as_deref()?)?;
    let path = card.image?;
    image_media_type(&path)?;
    let name = Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())?
        .to_owned();
    Some(ToolImage {
        name,
        title: card.title.trim().to_owned(),
        caption: card.body.trim().to_owned(),
    })
}

/// A message's parts in the web client's kinds. Messages saved before parts were kept, and the
/// person's own, have only their text, tools and approvals.
pub(super) fn parts(m: &Message, left: &mut usize) -> Vec<wire::Part> {
    let mut with_output = HashSet::new();
    for call in m.tools.iter().rev() {
        let size = call
            .output
            .as_deref()
            .map_or(0, |output| output.trim().len().min(OUTPUT_MAX));
        if size > *left {
            break;
        }
        *left -= size;
        with_output.insert(call.id.as_str());
    }
    let tool_map: Option<HashMap<&str, usize>> = (m.tools.len() > 8).then(|| {
        m.tools
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id.as_str(), i))
            .collect()
    });
    let approval_map: Option<HashMap<&str, usize>> = (m.approvals.len() > 8).then(|| {
        m.approvals
            .iter()
            .enumerate()
            .map(|(i, a)| (a.id.as_str(), i))
            .collect()
    });
    let tool = |id: &str| {
        let found = match &tool_map {
            Some(map) => map.get(id).and_then(|&i| m.tools.get(i)),
            None => m.tools.iter().find(|t| t.id == id),
        };
        found.map(|t| match t.said() {
            // What the agent told the person with its message tool reads as the reply's text.
            // Until its words arrive it goes as the call, which the phone shows as a reply on
            // its way rather than as a row.
            Some(said) => wire::Part::Text { text: said.into() },
            None => wire::Part::Tool {
                id: t.id.clone(),
                name: t.name.clone(),
                summary: t.summary.clone(),
                status: match t.status {
                    StepStatus::Pending | StepStatus::Running => ToolStatus::Running,
                    StepStatus::Done => ToolStatus::Done,
                    StepStatus::Error => ToolStatus::Failed,
                },
                output: if with_output.contains(id) {
                    clip_output(t.output.as_deref().unwrap_or_default())
                } else {
                    String::new()
                },
                image: tool_image(t),
            },
        })
    };
    let approval = |id: &str| {
        let found = match &approval_map {
            Some(map) => map.get(id).and_then(|&i| m.approvals.get(i)),
            None => m.approvals.iter().find(|a| a.id == id),
        };
        found.map(|a| wire::Part::Approval {
            id: a.id.clone(),
            title: a.title.clone(),
            detail: a.detail.clone(),
            questions: a.questions.clone(),
            state: match a.status {
                ApprovalStatus::Pending => ApprovalState::Pending,
                ApprovalStatus::Allowed => ApprovalState::Allowed,
                ApprovalStatus::Denied => ApprovalState::Denied,
                ApprovalStatus::Expired => ApprovalState::Expired,
            },
            answers: a
                .answers
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect::<BTreeMap<_, _>>(),
            secret: a.secret.is_some(),
        })
    };
    let mut parts = Vec::new();
    if m.parts.is_empty() {
        if !m.text.is_empty() {
            parts.push(wire::Part::Text {
                text: m.text.clone(),
            });
        }
        parts.extend(m.tools.iter().filter_map(|t| tool(&t.id)));
        parts.extend(m.approvals.iter().filter_map(|a| approval(&a.id)));
    }
    for part in &m.parts {
        match part {
            Part::Text { text } | Part::Plan { text } => {
                parts.push(wire::Part::Text { text: text.clone() });
            }
            Part::Thinking { text, .. } => {
                parts.push(wire::Part::Reasoning { text: text.clone() });
            }
            Part::Tool { id } => parts.extend(tool(id)),
            Part::Approval { id } => parts.extend(approval(id)),
            Part::Compaction { .. } => {}
        }
    }
    if !m.plan.is_empty() {
        let steps = m
            .plan
            .iter()
            .map(|s| wire::PlanStep {
                text: s.text.clone(),
                status: match s.status {
                    StepStatus::Pending | StepStatus::Error => PlanStepStatus::Pending,
                    StepStatus::Running => PlanStepStatus::InProgress,
                    StepStatus::Done => PlanStepStatus::Completed,
                },
            })
            .collect();
        parts.push(wire::Part::Plan { steps });
    }
    if let Some(error) = &m.error {
        parts.push(wire::Part::Error {
            text: error.clone(),
        });
    }
    parts
}
