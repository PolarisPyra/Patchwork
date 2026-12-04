//! The core's chats and messages in the shapes the protocol has.

// Rust guideline compliant 2026-10-09

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use patchwork_protocol::chats as client;
use patchwork_protocol::messages::{self as wire, ApprovalState, PlanStepStatus, ToolStatus};
use serde_json::Value;

use crate::core::Core;
use crate::core::agents::Agent;
use crate::core::chats::{ApprovalStatus, Chat, Message, MessageStatus, Part, StepStatus, TaskStatus};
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
    client_chat_as(chat, core.turn_live(&chat.id))
}

/// A chat as the web client's `Chat` type has it, its turn `running` or not.
pub(super) fn client_chat_as(chat: &Chat, running: bool) -> client::Chat {
    client::Chat {
        id: chat.id.clone(),
        project_id: chat.project_id.clone(),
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
        worktree_path: None,
        branch: None,
        checkpoint_ref: None,
        run_of: None,
    }
}

/// When a chat left the list of chats: when it was archived, or when the agent it is a run of
/// was. An archived agent's runs are out of the sidebar, so a client has them as archived too.
pub(super) fn archived_at(own: Option<u64>, agent: Option<&Agent>) -> Option<u64> {
    own.or_else(|| u64::try_from(agent?.archived_at?).ok())
}

/// Has `chat` say which agent it is a run of, archived when that agent is.
pub(super) fn run_of(chat: &mut client::Chat, agent: Option<&Agent>) {
    let Some(agent) = agent else {
        return;
    };
    chat.archived_at = archived_at(chat.archived_at, Some(agent));
    chat.run_of = Some(client::RunOf {
        id: agent.id.clone(),
        name: agent.name.clone(),
    });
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
const LIST_OUTPUTS: usize = 4 * 1024 * 1024;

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
    let tool = |id: &str| {
        m.tools
            .iter()
            .find(|t| t.id == id)
            .map(|t| wire::Part::Tool {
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
            })
    };
    let approval = |id: &str| {
        m.approvals
            .iter()
            .find(|a| a.id == id)
            .map(|a| wire::Part::Approval {
                id: a.id.clone(),
                title: a.title.clone(),
                detail: a.detail.clone(),
                questions: a.questions.clone(),
                state: match a.status {
                    ApprovalStatus::Pending => ApprovalState::Pending,
                    ApprovalStatus::Allowed => ApprovalState::Allowed,
                    ApprovalStatus::Denied => ApprovalState::Denied,
                },
                answers: a
                    .answers
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect::<BTreeMap<_, _>>(),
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use patchwork_protocol::messages::Part;

    use super::{
        LIST_OUTPUTS, MESSAGE_OUTPUTS, OUTPUT_MAX, archived_at, client_messages, clip_output,
        run_of,
    };
    use patchwork_protocol::chats::Chat;
    use crate::core::agents::Agent;
    use crate::core::chats::MessageExt as _;
    use crate::core::chats::{Message, MessageStatus, Role};

    fn reply_with_calls(calls: usize) -> Arc<Message> {
        let mut reply = Message::new(Role::Assistant, "done".into(), MessageStatus::Complete);
        reply.tools = (0..calls)
            .map(|n| {
                serde_json::from_value(serde_json::json!({
                    "id": format!("{}-{n}", reply.id),
                    "name": "Bash",
                    "summary": "ls",
                    "status": "done",
                    "output": "x".repeat(OUTPUT_MAX),
                }))
                .expect("a tool call from its fields")
            })
            .collect();
        Arc::new(reply)
    }

    fn outputs(message: &patchwork_protocol::messages::Message) -> Vec<usize> {
        message
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::Tool { output, .. } => Some(output.len()),
                _ => None,
            })
            .collect()
    }

    fn agent(archived_at: Option<i64>) -> Agent {
        let mut agent: Agent = serde_json::from_value(serde_json::json!({
            "id": "a",
            "name": "Silver Panda",
            "instructions": "",
            "agent": "claude",
            "model": null,
            "effort": null,
            "accessMode": "supervised",
            "projects": [],
            "createdAt": 1,
        }))
        .expect("an agent from its fields");
        agent.archived_at = archived_at;
        agent
    }

    #[test]
    fn a_run_of_an_archived_agent_is_archived_when_its_agent_was() {
        assert_eq!(archived_at(None, Some(&agent(Some(7)))), Some(7));
        assert_eq!(archived_at(Some(3), Some(&agent(Some(7)))), Some(3));
        assert_eq!(archived_at(None, Some(&agent(None))), None);
        assert_eq!(archived_at(None, None), None);
    }

    #[test]
    fn a_run_names_its_agent_and_a_chat_names_none() {
        let mut listed: Chat = serde_json::from_value(
            serde_json::json!({ "id": "c", "title": "A run", "agent": "claude" }),
        )
        .expect("a chat from its fields");
        run_of(&mut listed, None);
        assert_eq!(listed.run_of, None);

        run_of(&mut listed, Some(&agent(Some(7))));
        let named = listed.run_of.as_ref().expect("the run names its agent");
        assert_eq!(
            (named.id.as_str(), named.name.as_str()),
            ("a", "Silver Panda")
        );
        assert_eq!(listed.archived_at, Some(7));
    }

    #[test]
    fn a_long_chat_is_listed_with_only_its_newest_tool_outputs() {
        let per_message = MESSAGE_OUTPUTS / OUTPUT_MAX;
        let messages: Vec<_> = (0..40).map(|_| reply_with_calls(200)).collect();
        let listed = client_messages("c1", &messages);

        assert_eq!(listed.len(), 40);
        let sent: usize = listed.iter().flat_map(outputs).sum();
        assert!(sent <= LIST_OUTPUTS, "{sent} bytes of output");
        let newest = outputs(&listed[39]);
        assert_eq!(newest.len(), 200, "every call is still listed");
        assert_eq!(newest[199], OUTPUT_MAX);
        assert_eq!(newest.iter().filter(|size| **size > 0).count(), per_message);
        assert_eq!(newest[0], 0, "the oldest calls of a message go without");
        assert!(outputs(&listed[0]).iter().all(|size| *size == 0));
    }

    #[test]
    fn tool_output_is_trimmed_and_clipped_on_a_char_boundary() {
        assert_eq!(clip_output("  ok \n"), "ok");
        let long = "é".repeat(OUTPUT_MAX);
        let clipped = clip_output(&long);
        assert!(clipped.ends_with('…'));
        assert!(clipped.len() <= OUTPUT_MAX + '…'.len_utf8());
    }
}
