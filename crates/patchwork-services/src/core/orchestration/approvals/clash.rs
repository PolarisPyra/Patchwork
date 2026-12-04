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
    /// The hook's answer to a call the rules let run: to let it, with what it writes now leased to
    /// the chat, or to refuse it while another chat writes there.
    pub(super) fn claim(
        &self,
        core: &Core,
        chat_id: &str,
        root: &Path,
        title: &str,
        target: &Target,
    ) -> Value {
        let run = json!({"deny": null});
        let claims = claims(target, root);
        if claims.is_empty() {
            return run;
        }
        // A sub agent works for the chat that started it, so they share their leases.
        let owner = core
            .store
            .chat(chat_id)
            .and_then(|chat| chat.parent)
            .map_or_else(|| chat_id.to_owned(), |parent| parent.chat_id);
        let Some(reply) = reply_id(core, &owner) else {
            return run;
        };
        let holder = Holder {
            chat_id: owner,
            reply_id: reply,
        };
        let live = |by: &Holder| {
            (self.is_running(&by.chat_id) || self.is_starting(&by.chat_id))
                && reply_id(core, &by.chat_id).as_deref() == Some(by.reply_id.as_str())
        };
        let Err((by, lease)) = core.leases.take(&holder, claims, live) else {
            return run;
        };
        let other = core
            .store
            .chat(&by.chat_id)
            .map_or_else(|| "Another chat".to_owned(), |chat| chat.title);
        let what = match &lease {
            Claim::File(path) => path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            Claim::Folder(_) => "this folder".to_owned(),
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
            "Another chat, \"{other}\" ({}), is working on {what}, so this call was not run. Nothing \
             is wrong with the call. Do work that doesn't touch it and try again later in this \
             reply; if there is none, end your reply and say what is left and which chat it waits \
             for. Don't work around this with another tool.",
            by.chat_id
        )})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_claims_what_it_writes() {
        let root = std::env::temp_dir();
        let of =
            |kind, resources: &[&str]| claims(&Target::new(kind, resources.iter().copied()), &root);
        let edit = of(PermissionKind::Edit, &["a.rs"]);
        assert_eq!(edit, [Claim::File(place(&root, "a.rs"))]);
        let build = of(PermissionKind::Command, &["cargo build"]);
        assert_eq!(build, [Claim::Folder(place(&root, ""))]);
        assert!(of(PermissionKind::Command, &["git status"]).is_empty());
        assert!(of(PermissionKind::Folder, &["a.rs"]).is_empty());
        assert!(of(PermissionKind::Web, &["https://example.test"]).is_empty());
    }
}
