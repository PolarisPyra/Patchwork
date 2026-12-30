//! Takes a chat's leases as its calls are let through, and refuses the call that would write where
//! another chat is working (see `crate::core::leases`).

use std::path::Path;

use serde_json::{Value, json};

use super::hooks::reply_id;
use crate::core::Core;
use crate::core::chats::{Approval, ApprovalExt, ApprovalStatus};
use crate::core::events::ChatEvent;
use crate::core::leases::{Claim, Holder, only_reads, place};
use crate::core::orchestration::{Runner, publish};
use crate::core::permissions::{PermissionKind, Target};

/// What a call of `target` in `root` writes. Empty for one that only reads.
fn claims(target: &Target, root: &Path) -> Vec<Claim> {
    let folder = || vec![Claim::Folder(place(root, ""))];
    match target.kind {
        PermissionKind::Edit if target.resources.is_empty() => folder(),
        PermissionKind::Edit => target
            .resources
            .iter()
            .map(|path| Claim::File(place(root, path)))
            .collect(),
        PermissionKind::Command if !target.resources.iter().all(|c| only_reads(c)) => folder(),
        _ => Vec::new(),
    }
}

impl Runner {
    fn has_running_child(&self, core: &Core, chat_id: &str) -> bool {
        // The ids are taken first, so the runner is never asked while the store is held.
        let children: Vec<String> = core.store.with_chats(|chats| {
            chats
                .iter()
                .filter(|chat| chat.parent.as_ref().is_some_and(|p| p.chat_id == chat_id))
                .map(|chat| chat.id.clone())
                .collect()
        });
        children
            .iter()
            .any(|id| self.is_running(id) || self.is_starting(id))
    }

    pub(in crate::core::orchestration) fn try_lease(
        &self,
        core: &Core,
        chat_id: &str,
        root: &Path,
        target: &Target,
    ) -> Result<(), (String, String, String)> {
        if core.store.with_settings(|s| s.allow_concurrent_agents) {
            return Ok(());
        }
        let claims = claims(target, root);
        if claims.is_empty() {
            return Ok(());
        }
        let owner = core
            .store
            .with_chat_as_held(chat_id, |chat| {
                chat.parent.as_ref().map(|parent| parent.chat_id.clone())
            })
            .flatten()
            .unwrap_or_else(|| chat_id.to_owned());
        let Some(reply) = reply_id(core, &owner) else {
            return Ok(());
        };
        let holder = Holder {
            chat_id: owner,
            reply_id: reply,
        };
        let live = |by: &Holder| {
            self.has_running_child(core, &by.chat_id)
                || ((self.is_running(&by.chat_id) || self.is_starting(&by.chat_id))
                    && reply_id(core, &by.chat_id).as_deref() == Some(by.reply_id.as_str()))
        };
        let Err((by, lease)) = core.leases.take(&holder, claims, live) else {
            return Ok(());
        };
        let other = core
            .store
            .with_chat_as_held(&by.chat_id, |chat| chat.title.clone())
            .unwrap_or_else(|| "Another chat".to_owned());
        let what = match &lease {
            Claim::File(path) => path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            Claim::Folder(_) => "this folder".to_owned(),
        };
        Err((by.chat_id, other, what))
    }

    pub(super) fn claim(
        &self,
        core: &Core,
        chat_id: &str,
        root: &Path,
        title: &str,
        target: &Target,
    ) -> Value {
        let run = json!({"deny": null});
        let Err((other_id, other, what)) = self.try_lease(core, chat_id, root, target) else {
            return run;
        };
        if let Some(message_id) = reply_id(core, chat_id) {
            let approval = Approval {
                status: ApprovalStatus::Denied,
                kind: Some(target.kind),
                auto: true,
                ..Approval::pending(
                    title.to_owned(),
                    format!("\"{other}\" is working on {what}"),
                )
            };
            publish(
                core,
                chat_id,
                ChatEvent::ApprovalRequested {
                    message_id,
                    approval,
                },
            );
        }
        json!({"deny": format!(
            "Another chat, \"{other}\" ({other_id}), is working on {what}, so this call was not run. Nothing \
             is wrong with the call. Do work that doesn't touch it and try again later in this \
             reply; if there is none, end your reply and say what is left and which chat it waits \
             for. Don't work around this with another tool."
        )})
    }
}
