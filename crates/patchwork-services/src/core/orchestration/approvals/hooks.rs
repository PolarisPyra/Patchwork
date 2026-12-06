//! Answers the permission hooks Codex and Antigravity run before a tool call (see
//! `permissions::hook`): a deny rule refuses the call, and an ask rule holds it until the user
//! answers in the transcript, like any approval.

// Rust guideline compliant 2026-10-09

use crate::core::chats::{ApprovalExt};
use crate::core::system::Locked;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::core::orchestration::turn::chat_run::HookDecision;
use crate::core::orchestration::turn::start::PendingApproval;
use crate::core::orchestration::{Runner, publish, unasked};
use crate::core::{Core, Error};
use crate::core::permissions::{self, Target, Unasked};
use crate::core::events::ChatEvent;
use crate::core::chats::{AccessMode, Approval, ApprovalStatus, Role};

struct HoldRequest {
    message_id: String,
    root: String,
    approval: Approval,
    target: Option<Target>,
}

impl Runner {
    /// The answer to a hook's `request` (its chat, root, title, detail, kind, and resources):
    /// `{"deny": reason}` to refuse the call, or `{"deny": null}` to let it run as the access
    /// mode decides.
    pub fn hook_request(&self, core: &Core, request: &Value, alive: &dyn Fn() -> bool) -> Value {
        let refused = |reason: &str| json!({"deny": reason});
        let text = |key: &str| request[key].as_str().unwrap_or_default().to_string();
        let (chat_id, root) = (text("chat"), text("root"));
        if root.trim().is_empty() {
            return refused("Patchwork could not determine the project folder for this call");
        }
        // A request whose kind this version cannot read is refused rather than let past the rules.
        let Ok(kind) = serde_json::from_value(request["kind"].clone()) else {
            return refused("Patchwork could not read this call to check it against its rules");
        };
        let resources = request["resources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        let target = Target::new(kind, resources);
        let full = core
            .store
            .chat(&chat_id)
            .is_some_and(|t| t.access_mode == AccessMode::FullAccess);
        let denied = match unasked(core, &chat_id, &root, &target, !full) {
            Unasked::Run => {
                return self.claim(core, &chat_id, Path::new(&root), &text("title"), &target);
            }
            Unasked::Refuse(decision) => Some(decision),
            Unasked::Ask => None,
        };
        let Some(message_id) = reply_id(core, &chat_id) else {
            return refused("This turn is no longer running");
        };
        let mut approval = Approval {
            kind: Some(kind),
            suggestions: permissions::suggest(&target, Path::new(&root)),
            ..Approval::pending(
                text("title"),
                crate::core::provider::one_line(&text("detail")),
            )
        };
        if let Some(decision) = denied {
            super::diagnostics::note_decision(&approval.id, &chat_id, "hook_rule_deny", false);
            approval.status = ApprovalStatus::Denied;
            approval.rule = Some(decision.rule);
            approval.auto = true;
            publish(
                core,
                &chat_id,
                ChatEvent::ApprovalRequested {
                    message_id,
                    approval,
                },
            );
            return refused("A Patchwork permission rule refuses this call. Do not try it again.");
        }

        super::diagnostics::note_requested(&approval.id, &chat_id, "hook_ask");
        let held = self.hold(
            core,
            &chat_id,
            HoldRequest {
                message_id,
                root: root.clone(),
                approval,
                target: Some(target.clone()),
            },
            alive,
        );
        match held {
            Ok(()) => {
                let result = self.claim(core, &chat_id, Path::new(&root), &text("title"), &target);
                if result["deny"].is_null() {
                    self.with_run(&chat_id, |run| {
                        if run.turn.is_some() {
                            run.grants.push((target, Instant::now()));
                        }
                    });
                }
                result
            }
            Err(reason) => refused(reason),
        }
    }

    /// Asks the person, in the latest reply of the chat `chat_id`, to allow what `title` and
    /// `detail` say, and waits for their answer while the chat's turn runs. Patchwork's own
    /// operations ask this way before they change something.
    ///
    /// # Errors
    ///
    /// Returns why not when the person declines or the turn ends first.
    pub(in crate::core::orchestration) fn confirm(
        &self,
        core: &Core,
        chat_id: &str,
        title: &str,
        detail: &str,
    ) -> Result<(), Error> {
        let message_id = reply_id(core, chat_id).ok_or("This turn is no longer running")?;
        let approval =
            Approval::pending(title.to_string(), crate::core::provider::one_line(detail));
        self.hold(
            core,
            chat_id,
            HoldRequest {
                message_id,
                root: String::new(),
                approval,
                target: None,
            },
            &|| true,
        )
        .map_err(Error::from)
    }

    /// Shows `approval` in the message `message_id` and waits until the person answers it or the
    /// turn of `chat_id` stops.
    fn hold(
        &self,
        core: &Core,
        chat_id: &str,
        request: HoldRequest,
        alive: &dyn Fn() -> bool,
    ) -> Result<(), &'static str> {
        let HoldRequest {
            message_id,
            root,
            approval,
            target,
        } = request;
        let (tx, rx) = mpsc::channel();
        let guard = self.with_run(chat_id, |run| {
            let turn = run.turn.as_ref()?;
            if turn.cancelled.load(Ordering::SeqCst) || turn.exited.load(Ordering::SeqCst) {
                return None;
            }
            turn.pending.locked().insert(
                approval.id.clone(),
                PendingApproval {
                    message_id: message_id.clone(),
                    reply: json!({"hook": approval.id}),
                    target,
                    root,
                },
            );
            let generation = turn.cancel_gen.load(Ordering::SeqCst);
            let guard = (
                Arc::clone(&turn.cancelled),
                Arc::clone(&turn.exited),
                Arc::clone(&turn.cancel_gen),
                generation,
            );
            run.hooks.insert(approval.id.clone(), tx);
            Some(guard)
        });
        let Some((cancelled, exited, cancel_gen, generation)) = guard else {
            return Err("This turn is no longer running");
        };
        let id = approval.id.clone();
        publish(
            core,
            chat_id,
            ChatEvent::ApprovalRequested {
                message_id: message_id.clone(),
                approval,
            },
        );
        let is_stopped = || {
            cancelled.load(Ordering::SeqCst)
                || exited.load(Ordering::SeqCst)
                || cancel_gen.load(Ordering::SeqCst) != generation
        };
        loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(HookDecision::Allowed) => return Ok(()),
                Ok(HookDecision::Declined) => {
                    return Err("The user declined this call. Do not try it again.");
                }
                Ok(HookDecision::Lapsed) => return Err("This turn is no longer running"),
                Err(RecvTimeoutError::Timeout) if !is_stopped() && alive() => {}
                Err(_) => {
                    let was_pending = self.with_run(chat_id, |run| {
                        run.hooks.remove(&id);
                        run.turn
                            .as_ref()
                            .is_some_and(|t| t.pending.locked().remove(&id).is_some())
                    });
                    if was_pending {
                        super::diagnostics::note_lapsed_stop();
                        publish(
                            core,
                            chat_id,
                            ChatEvent::ApprovalResolved {
                                message_id,
                                approval_id: id,
                                allowed: false,
                                answers: HashMap::new(),
                                rule: None,
                                auto: true,
                                expired: true,
                            },
                        );
                    }
                    return Err("This turn is no longer running");
                }
            }
        }
    }

    pub(in crate::core::orchestration) fn take_grant(
        &self,
        chat_id: &str,
        target: &Target,
        root: &Path,
    ) -> bool {
        const GRANT_TTL: Duration = Duration::from_secs(30);
        if target.resources.is_empty() {
            return false;
        }
        let now = Instant::now();
        self.with_run(chat_id, |run| {
            run.grants
                .retain(|(_, at)| now.saturating_duration_since(*at) < GRANT_TTL);
            let Some(i) = run.grants.iter().position(|(g, _)| {
                !g.resources.is_empty() && permissions::same_request(g, target, root)
            }) else {
                return false;
            };
            run.grants.remove(i);
            true
        })
    }
}

pub(super) fn reply_id(core: &Core, chat_id: &str) -> Option<String> {
    if let Some(id) = core.runner.active_message_id(chat_id) {
        return Some(id);
    }
    core.store.chat(chat_id).and_then(|t| {
        t.messages
            .iter()
            .rfind(|m| m.role == Role::Assistant)
            .map(|m| m.id.clone())
    })
}
