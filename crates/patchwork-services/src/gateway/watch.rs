//! Telling a conversation about the chats its dispatcher started or was asked to watch: what
//! they ask, and their reply when they finish. Also the dispatcher's way to pass an answer on.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;
use std::sync::Arc;

use super::inbound::{DENY, answers};
use super::notify::Notice;
use super::outbound::request;
use crate::core::provider::clip;
use super::platform::Platform;
use super::types::Button;
use crate::core::events::ChatEvent;
use crate::core::chats::{Approval, ApprovalStatus, MessageStatus, Chat};
use crate::core::{Core, Error};
#[allow(
    unused_imports,
    reason = "each file takes the core's gateway methods it calls"
)]
use crate::gateway::prelude::*;
use crate::gateway::hub::HUB;

/// The most characters of a watched chat's reply a conversation is sent.
const REPLY_LIMIT: usize = 300;

pub(crate) trait Watch {
    fn tell_watchers(self: &Arc<Self>, chat_id: &str, event: &ChatEvent) -> bool;

    fn show_request(
        &self,
        chat: &Chat,
        approval: &Approval,
        platform: Platform,
        conversation: &str,
    );

    fn answer_for_dispatcher(
        self: &Arc<Self>,
        dispatcher: &str,
        chat_id: &str,
        text: &str,
        approval_id: Option<&str>,
    ) -> Result<String, Error>;
}

impl Watch for Core {
    fn tell_watchers(self: &Arc<Self>, chat_id: &str, event: &ChatEvent) -> bool {
        if !matches!(
            event,
            ChatEvent::ApprovalRequested { .. }
                | ChatEvent::ApprovalResolved { .. }
                | ChatEvent::TurnCompleted { .. }
        ) {
            return false;
        }
        let Some(chat) = self.store().chat(chat_id) else {
            return !self.watchers(chat_id).is_empty();
        };
        let mut watchers = self.watchers(chat_id);
        if watchers.is_empty()
            && matches!(
                event,
                ChatEvent::ApprovalRequested { .. } | ChatEvent::ApprovalResolved { .. }
            )
            && let Some(parent) = &chat.parent
        {
            watchers = self.watchers(&parent.chat_id);
        }
        if watchers.is_empty() {
            return false;
        }
        match event {
            ChatEvent::ApprovalRequested { approval, .. }
                if !approval.auto && approval.status == ApprovalStatus::Pending =>
            {
                for w in watchers {
                    let core = Arc::clone(self);
                    let chat = chat.clone();
                    let approval = approval.clone();
                    let platform = w.platform;
                    let conversation = w.conversation;
                    HUB.enqueue(platform, move || {
                        core.show_request(&chat, &approval, platform, &conversation);
                    });
                }
            }
            ChatEvent::ApprovalResolved { approval_id, .. } => {
                if let Some(resolution) = super::outbound::Resolution::from_event(event) {
                    self.close_notices(approval_id, resolution);
                }
            }
            ChatEvent::TurnCompleted {
                message_id,
                status,
                error,
            } => {
                self.unwatch(chat_id);
                let Some(reply) = self.reply(chat_id, message_id, *status, error.clone()) else {
                    return true;
                };
                let how = if *status == MessageStatus::Complete {
                    "finished"
                } else {
                    "stopped"
                };
                let text = format!(
                    "{} {how}:\n\n{}",
                    self.heading(&chat),
                    clip(&reply, REPLY_LIMIT)
                );
                for w in watchers {
                    let core = Arc::clone(self);
                    let text = text.clone();
                    let platform = w.platform;
                    let conversation = w.conversation;
                    HUB.enqueue(platform, move || {
                        core.say(platform, &conversation, &text);
                    });
                }
            }
            _ => {}
        }
        true
    }

    fn show_request(
        &self,
        chat: &Chat,
        approval: &Approval,
        platform: Platform,
        conversation: &str,
    ) {
        if self.approval_waiting(&chat.id, &approval.id).is_none() {
            return;
        }
        let shown = HUB.lock().notices.iter().any(|n| {
            n.platform == platform && n.conversation == conversation && n.approval_id == approval.id
        });
        if shown {
            return;
        }
        let (text, buttons) = request(approval);
        let text = format!("{} asks:\n\n{text}", self.heading(chat));
        let buttons: Vec<Button> = buttons
            .into_iter()
            .map(|b| Button {
                label: b.label,
                reply: format!("/answer {} {}", approval.id, b.reply),
            })
            .collect();
        if self
            .try_say_with(platform, conversation, &text, &buttons)
            .is_ok()
            && approval.secret.is_none()
            && self.approval_waiting(&chat.id, &approval.id).is_some()
        {
            let mut state = HUB.lock();
            if !state.notices.iter().any(|n| {
                n.platform == platform
                    && n.conversation == conversation
                    && n.approval_id == approval.id
            }) {
                state.notices.push(Notice {
                    platform,
                    conversation: conversation.to_string(),
                    chat_id: chat.id.clone(),
                    approval_id: approval.id.clone(),
                });
            }
        }
    }

    fn answer_for_dispatcher(
        self: &Arc<Self>,
        dispatcher: &str,
        chat_id: &str,
        text: &str,
        approval_id: Option<&str>,
    ) -> Result<String, Error> {
        let chat = self
            .store()
            .chat(chat_id)
            .ok_or("That chat is no longer here")?;
        let conversations = self.bound_conversations(dispatcher);
        let watched = {
            let mut watchers = self.watchers(chat_id);
            if let Some(parent) = &chat.parent {
                watchers.extend(self.watchers(&parent.chat_id));
            }
            watchers.iter().any(|w| {
                conversations
                    .iter()
                    .any(|b| b.platform == w.platform && b.conversation == w.conversation)
            })
        };
        if !watched {
            return Err(
                "Only chats started or watched by this conversation can be answered here. Call notify_when_done first."
                    .into(),
            );
        }
        let waiting = self.waiting_approvals(chat_id);
        if waiting.is_empty() {
            return Err("That chat is not waiting for an answer".into());
        }
        let approval = if let Some(target_id) = approval_id {
            waiting
                .iter()
                .find(|a| a.id == target_id)
                .ok_or("That approval is no longer waiting")?
        } else if waiting.len() > 1 {
            if conversations.is_empty() {
                return Err("Several requests are waiting; answer them in Patchwork".into());
            }
            for approval in &waiting {
                for b in &conversations {
                    let core = Arc::clone(self);
                    let chat = chat.clone();
                    let approval = approval.clone();
                    let platform = b.platform;
                    let conversation = b.conversation.clone();
                    HUB.enqueue(platform, move || {
                        core.show_request(&chat, &approval, platform, &conversation);
                    });
                }
            }
            return Ok(
                "Several requests are waiting. Patchwork has shown each one with buttons for the person to answer."
                    .into(),
            );
        } else {
            &waiting[0]
        };
        if approval.secret.is_some() {
            return Err(
                "It asks for a secret, which the person enters in Patchwork on their computer"
                    .into(),
            );
        }
        let trimmed = text.trim();
        let word = trimmed.to_lowercase();
        let answerer = conversations
            .first()
            .map(|b| (b.platform, b.conversation.clone()));
        if !approval.questions.is_empty() {
            if word == "cancel" {
                if let Some((platform, conversation)) = &answerer {
                    HUB.record_answered(approval.id.clone(), *platform, conversation.clone());
                }
                if let Err(error) =
                    self.respond_approval(chat_id, &approval.id, false, HashMap::new(), None)
                {
                    if let Some((platform, conversation)) = &answerer {
                        HUB.clear_answered_if(&approval.id, *platform, conversation);
                    }
                    return Err(error);
                }
                return Ok("Dismissed.".into());
            }
            let parsed = answers(&approval.questions, trimmed).map_err(Error::from)?;
            if let Some((platform, conversation)) = &answerer {
                HUB.record_answered(approval.id.clone(), *platform, conversation.clone());
            }
            if let Err(error) = self.respond_approval(chat_id, &approval.id, true, parsed, None) {
                if let Some((platform, conversation)) = &answerer {
                    HUB.clear_answered_if(&approval.id, *platform, conversation);
                }
                return Err(error);
            }
            return Ok("Answered. The chat carries on.".into());
        }
        if DENY.contains(&word.as_str()) {
            if let Some((platform, conversation)) = &answerer {
                HUB.record_answered(approval.id.clone(), *platform, conversation.clone());
            }
            if let Err(error) =
                self.respond_approval(chat_id, &approval.id, false, HashMap::new(), None)
            {
                if let Some((platform, conversation)) = &answerer {
                    HUB.clear_answered_if(&approval.id, *platform, conversation);
                }
                return Err(error);
            }
            return Ok("Denied.".into());
        }
        if conversations.is_empty() {
            return Err("Only the person can allow that, in Patchwork on their computer".into());
        }
        for b in &conversations {
            let core = Arc::clone(self);
            let chat = chat.clone();
            let approval = approval.clone();
            let platform = b.platform;
            let conversation = b.conversation.clone();
            HUB.enqueue(platform, move || {
                core.show_request(&chat, &approval, platform, &conversation);
            });
        }
        Ok(
            "Only the person can allow that. Patchwork has shown them the request with buttons \
             to answer it, so say nothing more about allowing it."
                .into(),
        )
    }
}
