//! What making a message, an approval or an attachment needs beyond its data: a new id, the
//! time, the disk, and the saved secrets. The types live in `patchwork_domain`.

use std::collections::HashMap;
use std::sync::Arc;

use crate::core::Error;
use patchwork_domain::chats::{
    Approval, ApprovalStatus, Attachment, Message, MessageStatus, Part, Parts, Role,
};

/// Making an approval request.
pub(crate) trait ApprovalExt {
    /// A request waiting for the user's answer, with nothing but its title and detail.
    fn pending(title: String, detail: String) -> Self;
}

impl ApprovalExt for Approval {
    fn pending(title: String, detail: String) -> Self {
        Approval {
            id: crate::core::system::new_id(),
            title,
            detail,
            status: ApprovalStatus::Pending,
            questions: Vec::new(),
            answers: HashMap::new(),
            kind: None,
            suggestions: Vec::new(),
            rule: None,
            auto: false,
            secret: None,
            by_message: false,
        }
    }
}

/// Making an attachment from a path on disk.
pub(crate) trait AttachmentExt: Sized {
    /// Classifies a path that exists on disk.
    fn from_path(path: &str) -> Result<Self, Error>;
}

impl AttachmentExt for Attachment {
    fn from_path(path: &str) -> Result<Self, Error> {
        crate::harness::images::attachment(path)
    }
}
/// `text` with the saved secrets in it replaced, or `None` when it holds none.
fn hidden(text: &str) -> Option<String> {
    match crate::core::logging::hide(text) {
        std::borrow::Cow::Owned(hidden) => Some(hidden),
        std::borrow::Cow::Borrowed(_) => None,
    }
}

/// `text` with the saved secrets in it replaced, left as it is when it holds none.
fn hide(text: &mut String) {
    if let Some(hidden) = hidden(text) {
        *text = hidden;
    }
}

/// Making a message, and keeping secrets out of one.
pub(crate) trait MessageExt {
    /// A message with nothing in it yet but its text, made now with a new id.
    fn new(role: Role, text: String, status: MessageStatus) -> Self;

    /// Replaces every value of a secret Patchwork holds in what the reply says and what its
    /// tools printed, before the finished reply is saved: an agent that printed a key does
    /// not leave it in the database.
    fn hide_secrets(&mut self);
}

impl MessageExt for Message {
    fn new(role: Role, text: String, status: MessageStatus) -> Self {
        Message {
            id: crate::core::system::new_id(),
            role,
            text,
            created_at: crate::core::system::now_ms(),
            status,
            tools: Vec::new(),
            plan: Vec::new(),
            files: Vec::new(),
            error: None,
            approvals: Vec::new(),
            attachments: Vec::new(),
            steer: false,
            queued: false,
            background: Vec::new(),
            cut_off: false,
            refusal: None,
            parts: Parts::new(),
            finished_at: None,
            usage: None,
            turn: None,
            checks: None,
            review: None,
            cursor: None,
            via: None,
        }
    }

    fn hide_secrets(&mut self) {
        hide(&mut self.text);
        self.error.iter_mut().for_each(hide);
        for tool in &mut self.tools {
            let summary = hidden(&tool.summary);
            let output = tool.output.as_deref().and_then(hidden);
            if summary.is_some() || output.is_some() {
                let tool = Arc::make_mut(tool);
                if let Some(summary) = summary {
                    tool.summary = summary;
                }
                if let Some(output) = output {
                    tool.output = Some(output);
                }
            }
        }
        for task in &mut self.background {
            task.summary.iter_mut().for_each(hide);
            task.output.iter_mut().for_each(hide);
        }
        for approval in &mut self.approvals {
            hide(&mut approval.detail);
        }
        for part in self.parts.shared_mut() {
            let next = match part.as_ref() {
                Part::Text { text } | Part::Thinking { text, .. } | Part::Plan { text } => {
                    hidden(text)
                }
                Part::Compaction { summary, .. } => summary.as_deref().and_then(hidden),
                Part::Tool { .. } | Part::Approval { .. } => None,
            };
            if let Some(next) = next {
                match Arc::make_mut(part) {
                    Part::Text { text } | Part::Thinking { text, .. } | Part::Plan { text } => {
                        *text = next;
                    }
                    Part::Compaction { summary, .. } => *summary = Some(next),
                    Part::Tool { .. } | Part::Approval { .. } => {}
                }
            }
        }
    }
}
