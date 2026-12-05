//! Answering the approvals the agents wait on.

// Rust guideline compliant 2026-10-09

use gpui::App;
use patchwork_protocol::methods::AnswerApproval;
use patchwork_protocol::turns::AnswerParams;

use crate::session::Session;
use crate::stores::PendingApproval;

impl Session {
    /// Allows or denies a waiting approval.
    pub fn answer(approval: &PendingApproval, allow: bool, cx: &mut App) {
        let params = AnswerParams {
            chat_id: approval.chat_id.clone(),
            approval_id: approval.id.clone(),
            allow: Some(allow),
            answers: None,
        };
        let id = approval.id.clone();
        Self::call::<AnswerApproval>(params, cx, move |session, ()| {
            session.approvals.remove(&id);
        });
    }
}
