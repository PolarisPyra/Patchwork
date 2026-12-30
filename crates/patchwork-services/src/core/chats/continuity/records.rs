//! A view of the persisted conversation. Keep call/result pairs together and never
//! export private reasoning, permission grants, credentials, or provider session IDs.

use std::collections::HashMap;

use serde::Serialize;

use super::super::{Message, Part, Role, ToolCall};
use crate::core::Error;

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Event<'a> {
    Text {
        text: &'a str,
    },
    Proposal {
        text: &'a str,
    },
    Call {
        tool: &'a ToolCall,
    },
    Progress {
        plan: &'a [super::super::PlanStep],
    },
    Decision {
        question: &'a str,
        answers: &'a HashMap<String, Vec<String>>,
    },
    State {
        files: &'a [String],
        attachments: &'a [super::super::Attachment],
        tasks: &'a [super::super::BackgroundTask],
        checks: Option<&'a super::super::TurnChecks>,
        review: Option<&'a super::super::TurnReview>,
        error: Option<&'a str>,
        cut_off: bool,
    },
}

#[derive(Serialize)]
pub(super) struct Record<'a> {
    pub message: usize,
    pub part: usize,
    pub role: Role,
    status: super::super::MessageStatus,
    pub event: Event<'a>,
}

impl Record<'_> {
    pub fn encode(&self) -> Result<String, Error> {
        serde_json::to_string(self)
            .map_err(|e| format!("Cannot encode conversation record: {e}").into())
    }
}

pub(super) fn visible(message: &Message) -> bool {
    !message.queued
        && !(message.role == Role::User
            && (patchwork_domain::goal::is_goal_continuation(&message.text)
                || patchwork_domain::goal::is_upkeep(&message.text)))
}

/// Indices are relative to the saved chat, including skipped messages. Older
/// imports lack ordered parts and may only have a text field and tool list.
pub(super) fn records<'a>(index: usize, m: &'a Message, out: &mut Vec<Record<'a>>) {
    if !visible(m) {
        return;
    }
    let start = out.len();
    let mut push = |event| {
        out.push(Record {
            message: index,
            part: out.len() - start,
            role: m.role,
            status: m.status,
            event,
        });
    };
    let mut calls: HashMap<_, _> = m
        .tools
        .iter()
        .map(|t| (t.id.as_str(), t.as_ref()))
        .collect();
    let mut rest = m.text.as_str();
    let ordered = m.parts.iter().all(|part| {
        if let Part::Text { text } = part {
            let Some(next) = rest.strip_prefix(text) else {
                return false;
            };
            rest = next;
        }
        true
    }) && rest.is_empty();
    if !ordered && !m.text.is_empty() {
        push(Event::Text { text: &m.text });
    }
    for part in &m.parts {
        match part {
            Part::Text { text } if ordered && !text.is_empty() => push(Event::Text { text }),
            Part::Plan { text } => push(Event::Proposal { text }),
            Part::Tool { id } => {
                if let Some(tool) = calls.remove(id.as_str()) {
                    push(Event::Call { tool });
                }
            }
            _ => {}
        }
    }
    for tool in &m.tools {
        if calls.remove(tool.id.as_str()).is_some() {
            push(Event::Call { tool });
        }
    }
    for approval in &m.approvals {
        if approval.secret.is_none() && !approval.answers.is_empty() {
            push(Event::Decision {
                question: &approval.title,
                answers: &approval.answers,
            });
        }
    }
    if !m.plan.is_empty() {
        push(Event::Progress { plan: &m.plan });
    }
    if !m.files.is_empty()
        || !m.attachments.is_empty()
        || !m.background.is_empty()
        || m.checks.is_some()
        || m.review.is_some()
        || m.error.is_some()
        || m.cut_off
        || m.status != super::super::MessageStatus::Complete
    {
        push(Event::State {
            files: &m.files,
            attachments: &m.attachments,
            tasks: &m.background,
            checks: m.checks.as_ref(),
            review: m.review.as_ref(),
            error: m.error.as_deref(),
            cut_off: m.cut_off,
        });
    }
}
