//! The calls an agent asks to make: those its access mode runs without asking, the tools Patchwork
//! serves it, and the approvals the user answers.

use crate::core::chats::{ApprovalExt};
use crate::core::system::Locked;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde_json::Value;

use crate::core::events::ChatEvent;
use crate::core::orchestration::decide;
use crate::core::orchestration::output::stream::Unsaved;
use crate::core::orchestration::tasks::jobs;
use crate::core::orchestration::turn::process::write_line;
use crate::core::orchestration::turn::start::{PendingApproval, Turn};
use crate::core::orchestration::unasked;
use crate::core::permissions;
use crate::core::provider::{self, Parsed, ProviderKind, antigravity};
use crate::core::chats::{Approval, ApprovalStatus, Question};

/// A call the access mode runs without asking runs unless a rule refuses it or asks. Returns the
/// item to handle: the approval to ask for in place of such a call, or None once it has run.
pub(super) fn screen(turn: &Turn, unsaved: &mut Unsaved, item: Parsed) -> Option<Parsed> {
    let Parsed::Check {
        title,
        detail,
        reply,
        target,
    } = item
    else {
        return Some(item);
    };
    if turn.cancelled.load(Ordering::SeqCst) {
        let mut cancel_reply = reply;
        cancel_reply["cancel"] = Value::Bool(true);
        write_line(
            &turn.stdin,
            &provider::approval_reply(turn.agent, &cancel_reply, false, &HashMap::new()),
        );
        return None;
    }
    let asks = *turn.mode.locked() != crate::core::chats::AccessMode::FullAccess;
    if unasked(&turn.core, &turn.chat_id, &turn.root, &target, asks) == permissions::Unasked::Run {
        if let Some(reason) = refused_by_hook(turn, &target) {
            let approval = Approval {
                kind: Some(target.kind),
                status: ApprovalStatus::Denied,
                auto: true,
                ..Approval::pending(title, format!("{reason}: {detail}"))
            };
            crate::core::orchestration::approvals::diagnostics::note_decision(
                &approval.id,
                &turn.chat_id,
                "pre_tool_hook_deny",
                false,
            );
            let mut reply = reply;
            reply["message"] = Value::from(reason.as_str());
            write_line(
                &turn.stdin,
                &provider::approval_reply(turn.agent, &reply, false, &HashMap::new()),
            );
            turn.publish_after_text(
                unsaved,
                ChatEvent::ApprovalRequested {
                    message_id: turn.message_id.clone(),
                    approval,
                },
            );
            return None;
        }
        if let Err((other_id, other, what)) =
            turn.core
                .runner
                .try_lease(&turn.core, &turn.chat_id, Path::new(&turn.root), &target)
        {
            let approval = Approval {
                kind: Some(target.kind),
                status: ApprovalStatus::Denied,
                auto: true,
                ..Approval::pending(title, format!("\"{other}\" is working on {what}"))
            };
            crate::core::orchestration::approvals::diagnostics::note_decision(
                &approval.id,
                &turn.chat_id,
                "lease_conflict",
                false,
            );
            let mut reply = reply;
            reply["message"] = Value::from(format!(
                "Another chat, \"{other}\" ({other_id}), is working on {what}, so this call was not run."
            ));
            write_line(
                &turn.stdin,
                &provider::approval_reply(turn.agent, &reply, false, &HashMap::new()),
            );
            turn.publish_after_text(
                unsaved,
                ChatEvent::ApprovalRequested {
                    message_id: turn.message_id.clone(),
                    approval,
                },
            );
            return None;
        }
        write_line(
            &turn.stdin,
            &provider::approval_reply(turn.agent, &reply, true, &HashMap::new()),
        );
        return None;
    }
    Some(Parsed::Approval {
        title,
        detail,
        reply,
        questions: Vec::new(),
        target: Some(target),
    })
}

/// Runs a call to an MCP tool off the reading thread and writes its result back to the agent.
pub(super) fn call_tool(turn: &Turn, id: Value, server: String, tool: String, arguments: Value) {
    let stdin = Arc::clone(&turn.stdin);
    let (cancelled, exited, cancel_gen) = (
        Arc::clone(&turn.cancelled),
        Arc::clone(&turn.exited),
        Arc::clone(&turn.cancel_gen),
    );
    let generation = cancel_gen.load(Ordering::SeqCst);
    let chat_id = turn.chat_id.clone();
    // Patchwork's own agent has its commands run here, so they can outlive it.
    let job = (turn.agent.capabilities().patchwork_runs_commands
        && crate::core::mcp::naming::is_own_server(&server)
        && jobs::TOOLS.contains(&tool.as_str()))
    .then(|| {
        (
            Arc::clone(&turn.core),
            jobs::Origin {
                chat_id: turn.chat_id.clone(),
                message_id: turn.message_id.clone(),
                tool_id: id.as_str().unwrap_or_default().to_string(),
                root: turn.root.clone(),
            },
        )
    });
    std::thread::spawn(move || {
        let stopped = || {
            cancelled.load(Ordering::SeqCst)
                || exited.load(Ordering::SeqCst)
                || cancel_gen.load(Ordering::SeqCst) != generation
        };
        let result = if let Some((app, from)) = job {
            jobs::call(&app, &from, &tool, &arguments, &stopped)
        } else if crate::core::mcp::naming::is_own_server(&server) {
            crate::core::mcp::call_own(&chat_id, &tool, &arguments, &stopped)
        } else {
            crate::core::mcp::call(&server, &tool, &arguments, &stopped)
        };
        write_line(&stdin, &provider::api::mcp_reply(&id, result));
    });
}

/// Why a hook refuses the call a request asks to make, if one does.
///
/// An agent with no hooks of its own asks Patchwork before these calls, so Patchwork runs the
/// user's hooks for before a tool call here, as the other agents run them themselves.
fn refused_by_hook(turn: &Turn, target: &permissions::Target) -> Option<String> {
    let event = crate::core::extensions::hooks::HookEvent::PreToolUse;
    if !turn.agent.capabilities().patchwork_runs_hooks {
        return None;
    }
    let hooks = crate::core::extensions::hooks::agent_hooks(&turn.core.store.settings());
    let root = crate::core::system::ssh::here(&turn.root);
    target.resources.iter().find_map(|resource| {
        let (tool, input) = provider::hooks::opencode_call(target.kind, resource)?;
        let call = serde_json::json!({
            "session_id": turn.session_id,
            "cwd": root,
            "hook_event_name": event.cli_name(),
            "tool_name": tool,
            "tool_input": input,
        });
        hooks
            .iter()
            .filter(|hook| hook.event == event && hook.matches(&tool))
            .find_map(|hook| crate::core::extensions::hooks::run_tool_hook(hook, &call, &turn.root))
    })
}

/// Asks the user to approve a call, unless a hook, a grant from a permission hook, or a
/// permission rule answers it first.
pub(super) fn request_approval(
    turn: &Turn,
    unsaved: &mut Unsaved,
    title: String,
    detail: String,
    reply: Value,
    questions: Vec<Question>,
    target: Option<permissions::Target>,
) {
    // A question the agent ended its reply on outlives the reply: no turn holds it, so answering
    // it sends the answer as the next message (see `answer_in_new_turn`). There is nothing to
    // write back to the agent, so a Stop leaves it unasked.
    if reply.get(antigravity::BY_MESSAGE).is_some() {
        if !turn.cancelled.load(Ordering::SeqCst) {
            let approval = Approval {
                questions,
                by_message: true,
                ..Approval::pending(title, detail)
            };
            crate::core::orchestration::approvals::diagnostics::note_requested(
                &approval.id,
                &turn.chat_id,
                "by_message_question",
            );
            turn.publish_after_text(
                unsaved,
                ChatEvent::ApprovalRequested {
                    message_id: turn.message_id.clone(),
                    approval,
                },
            );
        }
        return;
    }
    if turn.cancelled.load(Ordering::SeqCst) {
        let mut cancel_reply = reply;
        cancel_reply["cancel"] = Value::Bool(true);
        write_line(
            &turn.stdin,
            &provider::approval_reply(turn.agent, &cancel_reply, false, &HashMap::new()),
        );
        return;
    }
    let mut approval = Approval {
        questions,
        by_message: reply["async_question"] == true,
        kind: target.as_ref().map(|t| t.kind),
        suggestions: target
            .as_ref()
            .map(|t| permissions::suggest(t, Path::new(&turn.root)))
            .unwrap_or_default(),
        ..Approval::pending(title, detail)
    };
    let refused = target.as_ref().and_then(|t| refused_by_hook(turn, t));
    if let Some(reason) = refused {
        crate::core::orchestration::approvals::diagnostics::note_decision(
            &approval.id,
            &turn.chat_id,
            "pre_tool_hook_deny",
            false,
        );
        let mut reply = reply;
        reply["message"] = Value::from(reason.as_str());
        write_line(
            &turn.stdin,
            &provider::approval_reply(turn.agent, &reply, false, &HashMap::new()),
        );
        approval.detail = format!("{reason}: {}", approval.detail);
        approval.status = ApprovalStatus::Denied;
        approval.auto = true;
        turn.publish_after_text(
            unsaved,
            ChatEvent::ApprovalRequested {
                message_id: turn.message_id.clone(),
                approval,
            },
        );
        return;
    }
    let decision = target
        .as_ref()
        .and_then(|t| decide(&turn.core, &turn.chat_id, &turn.root, t));
    if let Some(decision) = &decision
        && !decision.allow
    {
        crate::core::orchestration::approvals::diagnostics::note_decision(
            &approval.id,
            &turn.chat_id,
            "rule_deny",
            false,
        );
        write_line(
            &turn.stdin,
            &provider::approval_reply(turn.agent, &reply, false, &HashMap::new()),
        );
        approval.status = ApprovalStatus::Denied;
        approval.rule = Some(decision.rule.clone());
        approval.auto = true;
        turn.publish_after_text(
            unsaved,
            ChatEvent::ApprovalRequested {
                message_id: turn.message_id.clone(),
                approval,
            },
        );
        return;
    }
    if target.as_ref().is_some_and(|t| {
        turn.core
            .runner
            .take_grant(&turn.chat_id, t, Path::new(&turn.root))
    }) {
        crate::core::orchestration::approvals::diagnostics::note_decision(
            &approval.id,
            &turn.chat_id,
            "hook_grant",
            true,
        );
        write_line(
            &turn.stdin,
            &provider::approval_reply(turn.agent, &reply, true, &HashMap::new()),
        );
        return;
    }
    if let Some(decision) = decision {
        if let Some(target) = target.as_ref()
            && let Err((other_id, other, what)) =
                turn.core
                    .runner
                    .try_lease(&turn.core, &turn.chat_id, Path::new(&turn.root), target)
        {
            crate::core::orchestration::approvals::diagnostics::note_decision(
                &approval.id,
                &turn.chat_id,
                "lease_conflict",
                false,
            );
            let mut reply = reply;
            reply["message"] = Value::from(format!(
                "Another chat, \"{other}\" ({other_id}), is working on {what}, so this call was not run."
            ));
            write_line(
                &turn.stdin,
                &provider::approval_reply(turn.agent, &reply, false, &HashMap::new()),
            );
            approval.detail = format!("\"{other}\" is working on {what}");
            approval.status = ApprovalStatus::Denied;
            approval.auto = true;
            turn.publish_after_text(
                unsaved,
                ChatEvent::ApprovalRequested {
                    message_id: turn.message_id.clone(),
                    approval,
                },
            );
            return;
        }
        crate::core::orchestration::approvals::diagnostics::note_decision(
            &approval.id,
            &turn.chat_id,
            "rule_allow",
            true,
        );
        write_line(
            &turn.stdin,
            &provider::approval_reply(turn.agent, &reply, true, &HashMap::new()),
        );
        approval.status = ApprovalStatus::Allowed;
        approval.rule = Some(decision.rule);
        approval.auto = true;
        turn.publish_after_text(
            unsaved,
            ChatEvent::ApprovalRequested {
                message_id: turn.message_id.clone(),
                approval,
            },
        );
        return;
    }
    crate::core::orchestration::approvals::diagnostics::note_requested(
        &approval.id,
        &turn.chat_id,
        if approval.questions.is_empty() {
            "prompt"
        } else {
            "question"
        },
    );
    turn.pending.locked().insert(
        approval.id.clone(),
        PendingApproval {
            message_id: turn.message_id.clone(),
            reply,
            target,
            root: turn.root.clone(),
        },
    );
    turn.publish_after_text(
        unsaved,
        ChatEvent::ApprovalRequested {
            message_id: turn.message_id.clone(),
            approval,
        },
    );
}
