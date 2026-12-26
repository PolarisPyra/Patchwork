//! Answering the approvals a turn waits on: by the user, or by the permission rules once they
//! change.

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::core::orchestration::turn::chat_run::HookDecision;
use crate::core::orchestration::turn::process::write_line;
use crate::core::orchestration::{Runner, publish};
use crate::core::events::ChatEvent;
use crate::core::Core;
use crate::core::permissions::{self, Decision, RuleRef, Target};
use crate::core::provider;
use crate::core::chats::{AccessMode, ApprovalStatus, Question};

/// The user's answer to an approval request: whether it was allowed, any answers to questions,
/// and the rule the user saved with it.
#[derive(Debug)]
pub struct ApprovalDecision<'a> {
    pub approval_id: &'a str,
    pub allow: bool,
    pub answers: HashMap<String, Vec<String>>,
    pub rule: Option<RuleRef>,
}

/// What the permission rules answer to `target` in the chat, or None to ask the user.
pub(in crate::core::orchestration) fn decide(
    core: &Core,
    chat_id: &str,
    root: &str,
    target: &Target,
) -> Option<Decision> {
    let (project_id, attachments) = chat_scope(core, chat_id);
    let settings = core.store.settings();
    permissions::decide(
        &settings.permissions,
        project_id.as_deref(),
        std::path::Path::new(root),
        target,
        &readable(attachments, &settings),
    )
}

/// What the permission rules answer to `target` in the chat when the access mode runs it
/// without asking.
pub(in crate::core::orchestration) fn unasked(
    core: &Core,
    chat_id: &str,
    root: &str,
    target: &Target,
    asks: bool,
) -> permissions::Unasked {
    let (project_id, attachments) = chat_scope(core, chat_id);
    let settings = core.store.settings();
    permissions::unasked(
        &settings.permissions,
        project_id.as_deref(),
        std::path::Path::new(root),
        target,
        &readable(attachments, &settings),
        asks,
    )
}

/// The project id and attached file/folder paths of `chat_id`, borrowed from the store without
/// cloning the chat. The store lock is released before any permission check or skill lookup.
fn chat_scope(core: &Core, chat_id: &str) -> (Option<String>, Vec<std::path::PathBuf>) {
    core.store
        .with_chat(chat_id, |chat| {
            let attachments = chat
                .messages
                .iter()
                .flat_map(|m| &m.attachments)
                .map(|a| std::path::PathBuf::from(&a.path))
                .collect();
            (chat.project_id.clone(), attachments)
        })
        .unwrap_or_default()
}

/// The folders a chat's agent reads without asking: the skills and every file and folder the user
/// attached in the chat.
fn readable(
    attachments: Vec<std::path::PathBuf>,
    settings: &crate::core::settings::Settings,
) -> Vec<std::path::PathBuf> {
    let mut folders = crate::core::extensions::skills::folders(settings);
    folders.extend(attachments);
    folders
}

impl Runner {
    /// Sends the user's answer to a pending approval and records it.
    pub(crate) fn respond(
        &self,
        core: &Arc<Core>,
        chat_id: &str,
        decision: ApprovalDecision<'_>,
    ) -> Result<(), Error> {
        self.resolve(core, chat_id, decision, false)
    }

    /// Answers the pending approvals the permission rules now cover, in every running turn, once
    /// the user changed the rules.
    pub fn apply_rules(&self, core: &Arc<Core>) {
        let waiting: Vec<(String, String, Target, String)> = self.with_runs(|runs| {
            runs.iter()
                .filter_map(|(chat_id, run)| Some((chat_id, run.turn.as_ref()?)))
                .flat_map(|(chat_id, turn)| {
                    let pending = turn.pending.locked();
                    pending
                        .iter()
                        .filter_map(|(id, p)| {
                            let target = p.target.clone()?;
                            Some((chat_id.clone(), id.clone(), target, p.root.clone()))
                        })
                        .collect::<Vec<_>>()
                })
                .collect()
        });
        for (chat_id, approval_id, target, root) in waiting {
            let Some(Decision { allow, rule }) = decide(core, &chat_id, &root, &target) else {
                continue;
            };
            let decision = ApprovalDecision {
                approval_id: &approval_id,
                allow,
                answers: HashMap::new(),
                rule: Some(rule),
            };
            if let Err(e) = self.resolve(core, &chat_id, decision, true)
                && e.to_string() != "This request was already answered"
            {
                log::warn!(chat = chat_id.as_str(), approval = approval_id.as_str(), error:% = e; "apply_rules failed to resolve approval: {{error}}");
            }
        }
    }

    /// Hands the chat's new access mode to its running turn, and answers the approvals waiting
    /// there that Full Access runs without asking.
    ///
    /// True when the agent takes the mode without restarting, as Claude does and Antigravity does
    /// when staying on the same side of Full Access. Otherwise the agent needs a new process.
    pub(crate) fn set_access_mode(
        &self,
        core: &Arc<Core>,
        chat_id: &str,
        mode: AccessMode,
    ) -> bool {
        let found = self.with_turn(chat_id, |turn| {
            *turn.mode.locked() = mode;
            let live = match turn.agent {
                provider::AgentKind::Antigravity => {
                    if turn.launched_full_access == (mode == AccessMode::FullAccess) {
                        true
                    } else {
                        turn.stale.store(true, Ordering::SeqCst);
                        false
                    }
                }
                provider::AgentKind::Claude => {
                    write_line(&turn.stdin, &provider::claude::set_permission_mode(mode))
                }
                _ => {
                    turn.stale.store(true, Ordering::SeqCst);
                    false
                }
            };
            if mode != AccessMode::FullAccess {
                return (Vec::new(), live);
            }
            let waiting: Vec<(String, Target, String)> = turn
                .pending
                .locked()
                .iter()
                // A permission hook decides for itself; only the agent's own requests are answered.
                .filter(|(_, p)| p.reply.get("hook").is_none())
                .filter_map(|(id, p)| Some((id.clone(), p.target.clone()?, p.root.clone())))
                .collect();
            (waiting, live)
        });
        let Some((waiting, live)) = found else {
            return false;
        };
        for (approval_id, target, root) in waiting {
            if unasked(core, chat_id, &root, &target, false) != permissions::Unasked::Run {
                continue;
            }
            let decision = ApprovalDecision {
                approval_id: &approval_id,
                allow: true,
                answers: HashMap::new(),
                rule: None,
            };
            if let Err(e) = self.resolve(core, chat_id, decision, true)
                && e.to_string() != "This request was already answered"
            {
                log::warn!(chat = chat_id, approval = approval_id.as_str(), error:% = e; "set_access_mode failed to resolve approval: {{error}}");
            }
        }
        live
    }

    /// Sends an answer to a pending approval and records it; `auto` when a rule gave it.
    fn resolve(
        &self,
        core: &Arc<Core>,
        chat_id: &str,
        decision: ApprovalDecision<'_>,
        auto: bool,
    ) -> Result<(), Error> {
        let ApprovalDecision {
            approval_id,
            allow,
            answers,
            rule,
        } = decision;
        if !self.claim_recent_resolve(approval_id) {
            super::diagnostics::note_double_resolve();
            return Err("This request was already answered".into());
        }
        let waited = self.with_run(chat_id, |run| {
            let turn = run.turn.as_ref()?;
            let mut pending_map = turn.pending.locked();
            if allow
                && let Some(entry) = pending_map.get(approval_id)
                && let Some(qid) = entry.reply["question"].as_str()
                && entry.reply.get("picks").is_some()
            {
                let valid = answers
                    .get(qid)
                    .and_then(|v| v.first())
                    .is_some_and(|label| entry.reply["picks"][label.as_str()].is_string());
                if !valid {
                    return Some(Err("Choose one of the listed options"));
                }
            }
            let pending = pending_map.remove(approval_id)?;
            let cancelled = turn.cancelled.load(Ordering::SeqCst);
            let (agent, stdin) = (turn.agent, Arc::clone(&turn.stdin));
            let hook = pending
                .reply
                .get("hook")
                .is_some()
                .then(|| run.hooks.remove(approval_id));
            Some(Ok((agent, stdin, pending, hook, cancelled)))
        });
        let (agent, stdin, pending, hook, cancelled) = match waited {
            Some(Ok(found)) => found,
            Some(Err(reason)) => {
                self.release_recent_resolve(approval_id);
                return Err(reason.into());
            }
            None => {
                return answer_in_new_turn(
                    self,
                    core,
                    chat_id,
                    ApprovalDecision {
                        approval_id,
                        allow,
                        answers,
                        rule,
                    },
                    auto,
                );
            }
        };
        if allow && cancelled {
            super::diagnostics::note_lapsed_stop();
            if let Some(Some(sender)) = hook {
                let _ = sender.send(HookDecision::Lapsed);
            }
            publish(
                core,
                chat_id,
                ChatEvent::ApprovalResolved {
                    message_id: pending.message_id,
                    approval_id: approval_id.into(),
                    allowed: false,
                    answers: HashMap::new(),
                    rule: None,
                    auto: true,
                    expired: true,
                },
            );
            return Err("This turn was stopped".into());
        }
        match hook {
            Some(Some(sender)) => {
                let choice = if allow {
                    HookDecision::Allowed
                } else {
                    HookDecision::Declined
                };
                if sender.send(choice).is_err() {
                    super::diagnostics::note_write_failure();
                    publish(
                        core,
                        chat_id,
                        ChatEvent::ApprovalResolved {
                            message_id: pending.message_id,
                            approval_id: approval_id.into(),
                            allowed: false,
                            answers: HashMap::new(),
                            rule: None,
                            auto: true,
                            expired: true,
                        },
                    );
                    return Err("This request is no longer waiting".into());
                }
            }
            Some(None) => {
                publish(
                    core,
                    chat_id,
                    ChatEvent::ApprovalResolved {
                        message_id: pending.message_id,
                        approval_id: approval_id.into(),
                        allowed: false,
                        answers: HashMap::new(),
                        rule: None,
                        auto: true,
                        expired: true,
                    },
                );
                return Err("This request is no longer waiting".into());
            }
            None => {
                if allow
                    && let Some(target) = pending.target.as_ref()
                    && let Err((_, other, what)) =
                        self.try_lease(core, chat_id, std::path::Path::new(&pending.root), target)
                {
                    log::warn!(chat = chat_id, other:% = other, what:% = what; "non-hook approval allowed despite active lease");
                }
                let delivered = write_line(
                    &stdin,
                    &provider::approval_reply(agent, &pending.reply, allow, &answers),
                );
                if !delivered {
                    super::diagnostics::note_write_failure();
                    if allow && !answers.is_empty() {
                        return answer_in_new_turn(
                            self,
                            core,
                            chat_id,
                            ApprovalDecision {
                                approval_id,
                                allow,
                                answers,
                                rule,
                            },
                            auto,
                        );
                    }
                    publish(
                        core,
                        chat_id,
                        ChatEvent::ApprovalResolved {
                            message_id: pending.message_id,
                            approval_id: approval_id.into(),
                            allowed: false,
                            answers: HashMap::new(),
                            rule: None,
                            auto: true,
                            expired: true,
                        },
                    );
                    return Err("The agent is no longer running".into());
                }
            }
        }
        super::diagnostics::note_delivered(approval_id, chat_id, allow, auto);
        publish(
            core,
            chat_id,
            ChatEvent::ApprovalResolved {
                message_id: pending.message_id,
                approval_id: approval_id.into(),
                allowed: allow,
                answers,
                rule,
                auto,
                expired: false,
            },
        );
        Ok(())
    }
}

fn answer_in_new_turn(
    runner: &Runner,
    core: &Arc<Core>,
    chat_id: &str,
    decision: ApprovalDecision<'_>,
    auto: bool,
) -> Result<(), Error> {
    let ApprovalDecision {
        approval_id,
        allow,
        answers,
        rule,
    } = decision;
    let Some((message_id, questions)) = core
        .store
        .with_chat(chat_id, |chat| {
            chat.messages.iter().find_map(|message| {
                let approval = message
                    .approvals
                    .iter()
                    .find(|a| a.id == approval_id && a.status == ApprovalStatus::Pending)?;
                Some((message.id.clone(), approval.questions.clone()))
            })
        })
        .flatten()
    else {
        runner.release_recent_resolve(approval_id);
        return Err("This request was already answered".into());
    };
    if allow && questions.is_empty() {
        publish(
            core,
            chat_id,
            ChatEvent::ApprovalResolved {
                message_id,
                approval_id: approval_id.into(),
                allowed: false,
                answers: HashMap::new(),
                rule: None,
                auto: true,
                expired: true,
            },
        );
        return Err("This request expired when its turn ended".into());
    }
    if allow
        && let Some(text) = answer_message(&questions, &answers)
        && let Err(e) = core.send_question_answer(chat_id, text, approval_id)
    {
        runner.release_recent_resolve(approval_id);
        return Err(e);
    }
    let status = if allow {
        ApprovalStatus::Allowed
    } else {
        ApprovalStatus::Denied
    };
    let recorded = answers.clone();
    core.store.update_chat(chat_id, |chat| {
        for message in &mut chat.messages {
            let Some(at) = message.approvals.iter().position(|a| a.id == approval_id) else {
                continue;
            };
            let approval = &mut Arc::make_mut(message).approvals[at];
            approval.status = status;
            approval.answers.clone_from(&recorded);
            approval.rule.clone_from(&rule);
            approval.auto = auto;
            break;
        }
    })?;
    super::diagnostics::note_delivered(approval_id, chat_id, allow, auto);
    publish(
        core,
        chat_id,
        ChatEvent::ApprovalResolved {
            message_id,
            approval_id: approval_id.into(),
            allowed: allow,
            answers: answers.clone(),
            rule,
            auto,
            expired: false,
        },
    );
    Ok(())
}

/// What a person's answers say as a message of their own, so the agent that asked hears them even
/// when the session that asked is gone. Nothing when they answered no question.
fn answer_message(
    questions: &[Question],
    answers: &HashMap<String, Vec<String>>,
) -> Option<String> {
    let said: Vec<String> = questions
        .iter()
        .filter_map(|q| {
            let answer = answers.get(&q.id)?;
            let answer = answer.join(", ");
            (!answer.is_empty()).then(|| format!("My answer to “{}”: {answer}", q.question.trim()))
        })
        .collect();
    if said.is_empty() {
        return None;
    }
    Some(said.join("\n"))
}
