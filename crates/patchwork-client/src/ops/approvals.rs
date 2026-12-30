//! Answering the approvals the agents wait on.

use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{App, AppContext as _, BorrowAppContext as _};
use patchwork_protocol::methods::{AnswerApproval, ListApprovals};
use patchwork_protocol::turns::AnswerParams;
use patchwork_protocol::{Features, NoParams};

use crate::session::{Loaded, Session};
use crate::stores::PendingApproval;

impl Session {
    /// Allows or denies a waiting approval. `on_fail` hears why the Patchwork refused it.
    pub fn answer(
        approval: &PendingApproval,
        allow: bool,
        cx: &mut App,
        on_fail: impl FnOnce(String, &mut App) + 'static,
    ) {
        Self::submit_answer(approval, allow, None, cx, on_fail);
    }

    pub fn answer_questions(
        approval: &PendingApproval,
        answers: BTreeMap<String, Vec<String>>,
        cx: &mut App,
        on_fail: impl FnOnce(String, &mut App) + 'static,
    ) {
        Self::submit_answer(approval, true, Some(answers), cx, on_fail);
    }

    pub fn reload_approvals(cx: &mut App) {
        let supported = Self::get(cx)
            .server
            .as_ref()
            .is_some_and(|s| s.capabilities.has_feature(Features::APPROVAL_SYNC));
        if !supported {
            return;
        }
        let target = Self::get(cx)
            .sync_target
            .as_ref()
            .map(|(generation, versions)| (generation.clone(), versions.approvals));
        Self::load::<ListApprovals>(
            NoParams {},
            Loaded::Approvals,
            cx,
            move |session, answer| match answer {
                Ok((snapshot, _)) => {
                    session.approvals.replace(snapshot);
                    session.prune_archived_approvals();
                    if let Some((generation, version)) = target {
                        session.commit_sync(&generation, |cp| cp.approvals = Some(version));
                    }
                }
                Err(e) => session.connection.error = Some(e.short()),
            },
        );
    }

    fn submit_answer(
        approval: &PendingApproval,
        allow: bool,
        answers: Option<BTreeMap<String, Vec<String>>>,
        cx: &mut App,
        on_fail: impl FnOnce(String, &mut App) + 'static,
    ) {
        let Some(transport) = Self::get(cx).connection.transport.clone() else {
            on_fail("Not connected".into(), cx);
            return;
        };
        let taken = cx.update_global::<Self, _>(|session, _| {
            session.approvals.answering.insert(approval.id.clone())
        });
        if !taken {
            return;
        }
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
                let through = Self::get(cx).connection.is_through(&source);
                cx.update_global::<Self, _>(|session, _| {
                    session.approvals.answering.remove(&id);
                    if through && outcome.is_ok() {
                        session.approvals.remove(&id);
                    }
                });
                if let Err(e) = outcome {
                    on_fail(e.to_string(), cx);
                    if through {
                        Self::load_messages(chat_id, cx);
                        Self::reload_approvals(cx);
                    }
                }
            });
        })
        .detach();
    }
}
