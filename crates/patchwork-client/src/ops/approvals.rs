//! Answering the approvals the agents wait on.

// Rust guideline compliant 2026-10-09

use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::methods::{AnswerApproval, ListApprovals};
use patchwork_protocol::turns::AnswerParams;
use patchwork_protocol::{Features, NoParams};

use crate::session::{Loaded, Session};
use crate::stores::PendingApproval;

impl Session {
    /// Allows or denies a waiting approval.
    pub fn answer(approval: &PendingApproval, allow: bool, cx: &mut App) {
        Self::submit_answer(approval, allow, None, cx);
    }

    pub fn answer_questions(
        approval: &PendingApproval,
        answers: BTreeMap<String, Vec<String>>,
        cx: &mut App,
    ) {
        Self::submit_answer(approval, true, Some(answers), cx);
    }

    pub fn reload_approvals(cx: &mut App) {
        let supported = Self::get(cx)
            .server
            .as_ref()
            .is_some_and(|s| s.capabilities.has_feature(Features::APPROVAL_SYNC));
        if !supported {
            return;
        }
        Self::load::<ListApprovals>(NoParams {}, Loaded::Approvals, cx, |session, answer| {
            match answer {
                Ok((snapshot, _)) => session.approvals.replace(snapshot),
                Err(e) => session.connection.error = Some(e.to_string()),
            }
        });
    }

    fn submit_answer(
        approval: &PendingApproval,
        allow: bool,
        answers: Option<BTreeMap<String, Vec<String>>>,
        cx: &mut App,
    ) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            return;
        };
        let params = AnswerParams {
            chat_id: approval.chat_id.clone(),
            approval_id: approval.id.clone(),
            allow: Some(allow),
            answers,
        };
        let id = approval.id.clone();
        let chat_id = approval
            .parent_chat_id
            .clone()
            .unwrap_or_else(|| approval.chat_id.clone());
        let source = Arc::downgrade(&transport);
        let task = cx.background_spawn(async move { transport.call::<AnswerApproval>(&params) });
        cx.spawn(async move |cx| {
            let outcome = task.await;
            cx.update(|cx| {
                if !Self::get(cx).connection.is_through(&source) {
                    return;
                }
                match outcome {
                    Ok(()) => {
                        cx.update_global::<Self, _>(|session, _| {
                            session.approvals.remove(&id);
                        });
                    }
                    Err(e) => {
                        cx.update_global::<Self, _>(|session, _| {
                            session.connection.error = Some(e.to_string());
                        });
                        Self::load_messages(chat_id, cx);
                        Self::reload_approvals(cx);
                    }
                }
            });
        })
        .detach();
    }
}
