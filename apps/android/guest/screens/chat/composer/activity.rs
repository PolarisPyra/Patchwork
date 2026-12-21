use patchwork_ui::text::{full_elapsed};
use patchwork_protocol::messages::{
    ApprovalState, Message, MessageStatus, Part, PlanStep, PlanStepStatus, Role, ToolStatus,
};
use crate::screens::chat::messages::{single_line, tool_label};
use patchwork_domain::chats::is_message_call;

/// Whether what the agent is doing moves on or waits for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    Working,
    Waiting,
}

/// What the agent is doing, in a word, and for how long.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Activity {
    pub(super) label: String,
    pub(super) tone: Tone,
    pub(super) elapsed: Option<String>,
}

/// A tool running now, or a task left running in the background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WorkItem {
    pub(super) label: String,
    pub(super) detail: Option<String>,
    pub(super) tone: Tone,
    pub(super) elapsed: Option<String>,
}

/// Whether `part` is a call running now, and whether that call is a message to the person
/// whose words have not arrived yet, which reads as the reply being written.
fn running(part: &Part) -> Option<bool> {
    match part {
        Part::Tool {
            status: ToolStatus::Running,
            name,
            summary,
            ..
        } => Some(is_message_call(name, summary)),
        _ => None,
    }
}

fn latest(messages: &[Message]) -> Option<&Message> {
    messages
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)
}

fn live_reply(messages: &[Message]) -> Option<&Message> {
    messages
        .iter()
        .rev()
        .find(|m| m.role == Role::Assistant && m.status == MessageStatus::Streaming)
}

fn pending_approval_label(m: &Message) -> Option<&'static str> {
    let (has_questions, is_secret) = m.parts.iter().rev().find_map(|p| match p {
        Part::Approval {
            state: ApprovalState::Pending,
            questions,
            secret,
            ..
        } => Some((!questions.is_empty(), *secret)),
        _ => None,
    })?;
    Some(if is_secret {
        "Waiting for secret\u{2026}"
    } else if has_questions {
        "Waiting for answer\u{2026}"
    } else {
        "Waiting for approval\u{2026}"
    })
}

pub(super) fn waiting_activity(messages: &[Message]) -> Option<Activity> {
    let m = latest(messages).filter(|m| m.role == Role::Assistant)?;
    let label = pending_approval_label(m)?;
    Some(Activity {
        label: label.to_string(),
        tone: Tone::Waiting,
        elapsed: None,
    })
}

pub(super) fn working_activity(messages: &[Message], busy: bool, now: u64) -> Activity {
    if !busy {
        let mut waiting = false;
        let mut oldest: Option<u64> = None;
        for task in messages
            .iter()
            .filter(|m| m.status != MessageStatus::Queued)
            .flat_map(|m| &m.background)
        {
            waiting |= task.waiting;
            if task.started_at > 0 {
                oldest = Some(oldest.map_or(task.started_at, |ts| ts.min(task.started_at)));
            }
        }
        let elapsed = oldest
            .filter(|&ts| now >= ts)
            .map(|ts| full_elapsed(now - ts));
        let (label, tone) = if waiting {
            ("Waiting\u{2026}", Tone::Waiting)
        } else {
            ("Background tasks", Tone::Working)
        };
        return Activity {
            label: label.to_string(),
            tone,
            elapsed,
        };
    }
    if let Some(reply) = live_reply(messages) {
        let elapsed = (reply.created_at > 0 && now >= reply.created_at)
            .then(|| full_elapsed(now - reply.created_at));
        let (label, tone) = if let Some(label) = pending_approval_label(reply) {
            (label, Tone::Waiting)
        } else if reply.parts.iter().any(|p| running(p) == Some(false)) {
            ("Working\u{2026}", Tone::Working)
        } else if reply.parts.iter().any(|p| running(p) == Some(true)) {
            ("Responding\u{2026}", Tone::Working)
        } else {
            let label = match reply.parts.last() {
                Some(Part::Reasoning { .. }) => "Thinking\u{2026}",
                Some(Part::Text { text }) if !text.trim().is_empty() => "Responding\u{2026}",
                _ => "Working\u{2026}",
            };
            (label, Tone::Working)
        };
        return Activity {
            label: label.to_string(),
            tone,
            elapsed,
        };
    }
    let started_at = latest(messages)
        .filter(|m| m.role == Role::User)
        .map(|m| m.created_at)
        .filter(|&ts| ts > 0);
    let elapsed = started_at
        .filter(|&ts| now >= ts)
        .map(|ts| full_elapsed(now - ts));
    Activity {
        label: "Working\u{2026}".to_string(),
        tone: Tone::Working,
        elapsed,
    }
}

pub(super) fn working_items(messages: &[Message], busy: bool, now: u64) -> Vec<WorkItem> {
    let mut items: Vec<WorkItem> = if busy {
        live_reply(messages)
            .map(|m| {
                m.parts
                    .iter()
                    .filter_map(|p| match p {
                        Part::Tool {
                            status: ToolStatus::Running,
                            name,
                            summary,
                            ..
                        } if !is_message_call(name, summary) => Some(WorkItem {
                            label: tool_label(name, summary, ToolStatus::Running),
                            detail: None,
                            tone: Tone::Working,
                            elapsed: None,
                        }),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    items.extend(
        messages
            .iter()
            .filter(|m| m.status != MessageStatus::Queued)
            .flat_map(|m| &m.background)
            .map(|task| {
                let label = single_line(&task.description);
                WorkItem {
                    label: if label.is_empty() {
                        "Background task".to_string()
                    } else {
                        label
                    },
                    detail: task
                        .summary
                        .as_deref()
                        .map(single_line)
                        .filter(|s| !s.is_empty()),
                    tone: if task.waiting {
                        Tone::Waiting
                    } else {
                        Tone::Working
                    },
                    elapsed: (task.started_at > 0 && now >= task.started_at)
                        .then(|| full_elapsed(now - task.started_at)),
                }
            }),
    );
    items
}

/// The text of queued message `m`, and how many files it holds.
pub(super) fn queued_display(m: &Message) -> (String, usize) {
    let text = m
        .parts
        .iter()
        .filter_map(|p| match p {
            Part::Text { text } => Some(text.trim()).filter(|t| !t.is_empty()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    (text, m.attachments.len())
}

pub(super) fn plan_of(messages: &[Message], busy: bool) -> Option<&[PlanStep]> {
    if !busy || live_reply(messages).is_none() {
        return None;
    }
    messages
        .iter()
        .rev()
        .filter(|m| m.status != MessageStatus::Queued)
        .take_while(|m| m.role != Role::User)
        .filter(|m| m.role == Role::Assistant)
        .find_map(|m| {
            m.parts.iter().rev().find_map(|p| match p {
                Part::Plan { steps } if !steps.is_empty() => Some(steps.as_slice()),
                _ => None,
            })
        })
}

/// How many of `steps` are done.
pub(super) fn plan_done(steps: &[PlanStep]) -> usize {
    steps
        .iter()
        .filter(|s| s.status == PlanStepStatus::Completed)
        .count()
}
