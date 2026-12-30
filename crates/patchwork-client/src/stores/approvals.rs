//! The approvals and questions the agents wait on.

use patchwork_protocol::messages::{ApprovalState, Message, Part, Question};
use patchwork_protocol::turns::PendingApprovals;

/// An approval or a question an agent waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    /// The chat it is in.
    pub chat_id: String,
    /// The message it belongs to.
    pub message_id: String,
    /// The approval's own id, which an answer names.
    pub id: String,
    /// What the agent asks to do.
    pub title: String,
    /// More of it, such as the command.
    pub detail: String,
    pub questions: Vec<Question>,
    pub secret: bool,
    pub parent_chat_id: Option<String>,
}

/// Approvals the agents wait on, in every chat a push or a load has shown.
#[derive(Debug, Clone, Default)]
pub struct ApprovalsStore {
    /// The approvals, in the order they were seen.
    pub list: Vec<PendingApproval>,
    pub version: u64,
    /// The approvals whose answer is on its way, which take no other until it is settled.
    pub answering: std::collections::HashSet<String>,
}

impl ApprovalsStore {
    /// Keeps `message`'s waiting approvals, in place of what it had before.
    pub fn note(&mut self, message: &Message) {
        let parents: std::collections::HashMap<String, Option<String>> = self
            .list
            .iter()
            .filter(|a| a.message_id == message.id)
            .map(|a| (a.id.clone(), a.parent_chat_id.clone()))
            .collect();
        self.forget_message(&message.id);
        self.list
            .extend(message.parts.iter().filter_map(|part| match part {
                Part::Approval {
                    id,
                    title,
                    detail,
                    questions,
                    state: ApprovalState::Pending,
                    secret,
                    ..
                } => Some(PendingApproval {
                    chat_id: message.chat_id.clone(),
                    message_id: message.id.clone(),
                    id: id.clone(),
                    title: title.clone(),
                    detail: detail.clone(),
                    questions: questions.clone(),
                    secret: *secret,
                    parent_chat_id: parents.get(id).cloned().flatten(),
                }),
                _ => None,
            }));
    }

    pub fn replace(&mut self, snapshot: PendingApprovals) {
        if snapshot.version < self.version {
            return;
        }
        self.version = snapshot.version;
        self.list = snapshot
            .items
            .into_iter()
            .map(|item| PendingApproval {
                chat_id: item.chat_id,
                message_id: item.message_id,
                id: item.id,
                title: item.title,
                detail: item.detail,
                questions: item.questions,
                secret: item.secret,
                parent_chat_id: item.parent_chat_id,
            })
            .collect();
    }

    /// Drops approval `id`, once it is answered.
    pub fn remove(&mut self, id: &str) {
        self.list.retain(|a| a.id != id);
    }

    /// Drops every approval in chat `chat_id`.
    pub fn forget_chat(&mut self, chat_id: &str) {
        self.list
            .retain(|a| a.chat_id != chat_id && a.parent_chat_id.as_deref() != Some(chat_id));
    }

    /// Drops every approval on message `message_id`.
    pub fn forget_message(&mut self, message_id: &str) {
        self.list.retain(|a| a.message_id != message_id);
    }
}
