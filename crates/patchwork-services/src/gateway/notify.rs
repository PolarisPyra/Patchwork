//! Telling the pairings when a chat no conversation continues finishes, meets its goal,
//! fails or asks something,
//! and answering what it asks from the conversation they were told in.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::inbound::is_approval_word;
use super::outbound::outcome;
use crate::core::provider::clip;
use super::platform::Platform;
use super::types::Button;
use crate::core::Core;
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::notifications::{ChatAppsWhen, Kind, Notices, Place, resets_in};
use crate::platform::now_ms;
use crate::core::chats::{Approval, ApprovalStatus, Chat};
use crate::gateway::hub::HUB;

/// The most characters of a finished chat's reply a notice shows.
const REPLY_LIMIT: usize = 300;

/// A request sent to a conversation on a chat app, which it can answer until it is resolved.
pub(super) struct Notice {
    pub platform: Platform,
    pub conversation: String,
    pub chat_id: String,
    pub approval_id: String,
}

/// The app state key of the usage notices still showing a Continue when it resets button.
const RESETS: &str = "gateway.resets";

/// A usage notice sent to a conversation, deleted once the chat is set to continue, starts
/// another turn, or is deleted, so no stale button is left to press.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResetNotice {
    pub platform: Platform,
    pub conversation: String,
    pub chat_id: String,
    pub message_id: String,
}

impl Core {
    pub(super) fn notify(self: &Arc<Self>, chat_id: &str, event: &ChatEvent) {
        if let ChatEvent::ApprovalResolved { approval_id, .. } = event {
            if let Some(resolution) = super::outbound::Resolution::from_event(event) {
                Self::close_notices(approval_id, resolution);
            }
            return;
        }
        if matches!(event, ChatEvent::TurnCompleted { .. }) {
            let candidate_ids: Vec<String> = HUB
                .lock()
                .notices
                .iter()
                .filter(|n| n.chat_id == chat_id)
                .map(|n| n.approval_id.clone())
                .collect();
            let mut expired_ids = Vec::new();
            for id in candidate_ids {
                if !expired_ids.contains(&id) && self.approval_waiting(chat_id, &id).is_none() {
                    expired_ids.push(id);
                }
            }
            for id in expired_ids {
                Self::close_notices(&id, super::outbound::Resolution::Expired);
            }
        }
        let relevant = matches!(
            event,
            ChatEvent::ApprovalRequested { .. }
                | ChatEvent::TurnCompleted { .. }
                | ChatEvent::GoalUpdated { goal: Some(_) }
        );
        if !relevant {
            return;
        }
        let always = self
            .store()
            .with_settings(|s| s.notifications.chat_apps_when == ChatAppsWhen::Always);
        if !(always || self.away()) {
            return;
        }
        let Some((chat, _)) = self.store().chat_as_held(chat_id) else {
            return;
        };
        let Some(kind) = self.notice_kind(Place::ChatApps, &chat, event) else {
            return;
        };
        match event {
            ChatEvent::ApprovalRequested { approval, .. } => {
                for place in self.chat_places() {
                    let core = Arc::clone(self);
                    let chat = chat.clone();
                    let approval = approval.clone();
                    let platform = place.platform;
                    let conversation = place.conversation;
                    HUB.enqueue(platform, move || {
                        core.show_request(&chat, &approval, platform, &conversation);
                    });
                }
            }
            ChatEvent::GoalUpdated { goal: Some(goal) } => {
                let text = format!(
                    "{} met its goal:\n\n{}",
                    self.heading(&chat),
                    clip(&goal.objective, REPLY_LIMIT)
                );
                self.tell_finished(&chat, &text);
            }
            ChatEvent::TurnCompleted { .. } if kind == Kind::Usage => {
                let resets = self
                    .limit_reset(&chat)
                    .map(|at| format!(" It resets {}.", resets_in(at, now_ms())))
                    .unwrap_or_default();
                let text = format!("{} ran out of usage.{resets}", self.heading(&chat));
                let resume = Button {
                    label: "Continue when it resets".to_string(),
                    reply: format!("/resume {chat_id}"),
                };
                for place in self.chat_places() {
                    let core = Arc::clone(self);
                    let text = text.clone();
                    let resume = resume.clone();
                    let chat_id = chat_id.to_string();
                    let platform = place.platform;
                    let conversation = place.conversation;
                    HUB.enqueue(platform, move || {
                        let sent = Self::say_with(
                            platform,
                            &conversation,
                            &text,
                            std::slice::from_ref(&resume),
                        );
                        let Some(message_id) = sent else {
                            return;
                        };
                        let notice = ResetNotice {
                            platform,
                            conversation,
                            chat_id,
                            message_id,
                        };
                        if let Err(error) = core
                            .change_list(RESETS, |list: &mut Vec<ResetNotice>| list.push(notice))
                        {
                            log::warn!(error:% = error; "could not keep a usage notice: {{error}}");
                        }
                    });
                }
            }
            ChatEvent::TurnCompleted {
                message_id,
                status,
                error,
            } => {
                let Some(reply) = self.reply(chat_id, message_id, *status, error.clone()) else {
                    return;
                };
                let how = if kind == Kind::Failed {
                    "stopped"
                } else {
                    "finished"
                };
                let text = format!(
                    "{} {how}:\n\n{}",
                    self.heading(&chat),
                    clip(&reply, REPLY_LIMIT)
                );
                self.tell_finished(&chat, &text);
            }
            _ => {}
        }
    }

    /// Tells the person that a paused task's usage limit reset and it continues on the same
    /// account, on the desktop and in the chat apps that follow the chat.
    pub(crate) fn notify_limit_resumed(self: &Arc<Self>, chat_id: &str) {
        let Some((title, project_id)) = self.store().with_chat_as_held(chat_id, |chat| {
            (chat.title.clone(), chat.project_id.clone())
        }) else {
            return;
        };
        self.notify_desktop_kind(
            chat_id,
            Kind::Usage,
            &format!("{chat_id}/resumed"),
            "Usage limit reset",
            "The paused task continues on the same account.",
        );
        let allowed = self.store().with_settings(|s| {
            s.notifications
                .wants(Place::ChatApps, Kind::Usage, chat_id, project_id.as_deref())
        });
        let always = self
            .store()
            .with_settings(|s| s.notifications.chat_apps_when == ChatAppsWhen::Always);
        let wants = allowed && (always || self.away());
        if !wants {
            return;
        }
        let text = format!(
            "\u{201c}{title}\u{201d} can continue: its usage limit reset and it resumes on the same account."
        );
        for binding in self.bound_conversations(chat_id) {
            let platform = binding.platform;
            let conversation = binding.conversation;
            let text = text.clone();
            HUB.enqueue(platform, move || {
                Self::say(platform, &conversation, &text);
            });
        }
    }

    pub(super) fn flush_pending_approvals(self: &Arc<Self>, only_platform: Option<Platform>) {
        let always = self
            .store()
            .with_settings(|s| s.notifications.chat_apps_when == ChatAppsWhen::Always);
        if !(always || self.away()) {
            return;
        }
        let places: Vec<_> = self
            .chat_places()
            .into_iter()
            .filter(|place| only_platform.is_none_or(|p| place.platform == p))
            .collect();
        if places.is_empty() {
            return;
        }
        let chats: Vec<Chat> = self.store().with_chats(|chats| {
            chats
                .iter()
                .filter(|chat| {
                    chat.archived_at.is_none()
                        && chat.messages.iter().any(|m| {
                            m.approvals.iter().any(|a| {
                                a.status == ApprovalStatus::Pending && !a.auto && a.secret.is_none()
                            })
                        })
                })
                .map(|chat| Chat::clone(chat))
                .collect()
        });
        for chat in chats {
            let bound = !self.bound_conversations(&chat.id).is_empty();
            let running = self.turn_running(&chat.id);
            for message in &chat.messages {
                if bound && self.asked_on_chat_app(&chat.id, &message.id) {
                    continue;
                }
                for approval in &message.approvals {
                    if approval.status != ApprovalStatus::Pending
                        || approval.auto
                        || approval.secret.is_some()
                        || (!running && !approval.by_message)
                    {
                        continue;
                    }
                    let event = ChatEvent::ApprovalRequested {
                        message_id: message.id.clone(),
                        approval: approval.clone(),
                    };
                    if self.notice_kind(Place::ChatApps, &chat, &event).is_none() {
                        continue;
                    }
                    for place in &places {
                        let core = Arc::clone(self);
                        let chat = chat.clone();
                        let approval = approval.clone();
                        let platform = place.platform;
                        let conversation = place.conversation.clone();
                        HUB.enqueue(platform, move || {
                            core.show_request(&chat, &approval, platform, &conversation);
                        });
                    }
                }
            }
        }
    }

    fn tell_finished(self: &Arc<Self>, chat: &Chat, text: &str) {
        let mut buttons = vec![Button {
            label: "Mute this chat".to_string(),
            reply: format!("/mute {}", chat.id),
        }];
        if let Some(project) = &chat.project_id {
            buttons.push(Button {
                label: "Mute project".to_string(),
                reply: format!("/mute project {project}"),
            });
        }
        for place in self.chat_places() {
            let text = text.to_string();
            let buttons = buttons.clone();
            let platform = place.platform;
            let conversation = place.conversation;
            HUB.enqueue(platform, move || {
                let _ = Self::try_say_with(platform, &conversation, &text, &buttons);
            });
        }
    }

    pub(super) fn answer_notice(
        self: &Arc<Self>,
        platform: Platform,
        conversation: &str,
        text: &str,
    ) -> bool {
        let told: Vec<(String, String)> = HUB
            .lock()
            .notices
            .iter()
            .rev()
            .filter(|n| n.platform == platform && n.conversation == conversation)
            .map(|n| (n.chat_id.clone(), n.approval_id.clone()))
            .collect();
        let mut live: Vec<(String, Approval)> = Vec::new();
        for (chat_id, approval_id) in told {
            match self.approval_waiting(&chat_id, &approval_id) {
                Some(approval) => live.push((chat_id, approval)),
                None => HUB.lock().notices.retain(|n| n.approval_id != approval_id),
            }
        }
        match live.as_slice() {
            [] => false,
            [(chat_id, approval)] => {
                if approval.questions.is_empty() && !is_approval_word(text) {
                    return false;
                }
                self.answer(platform, conversation, chat_id, approval, text);
                true
            }
            [_, _, ..] => {
                if is_approval_word(text) {
                    Self::say(
                        platform,
                        conversation,
                        "Several requests are waiting. Press a button on the request you want to answer.",
                    );
                    return true;
                }
                false
            }
        }
    }

    pub(super) fn answer_by_id(
        self: &Arc<Self>,
        platform: Platform,
        conversation: &str,
        approval_id: &str,
        text: &str,
    ) {
        let chat_id = self.store().with_chats(|chats| {
            chats
                .iter()
                .find(|t| {
                    t.messages
                        .iter()
                        .any(|m| m.approvals.iter().any(|a| a.id == approval_id))
                })
                .map(|t| t.id.clone())
        });
        match chat_id.and_then(|id| Some((self.approval_waiting(&id, approval_id)?, id))) {
            Some((approval, id)) => self.answer(platform, conversation, &id, &approval, text),
            None => Self::say(platform, conversation, "That request is no longer waiting."),
        }
    }

    pub(super) fn approval_waiting(&self, chat_id: &str, approval_id: &str) -> Option<Approval> {
        let running = self.turn_running(chat_id);
        self.store()
            .with_chat_as_held(chat_id, |chat| {
                chat.messages
                    .iter()
                    .flat_map(|m| m.approvals.iter())
                    .find(|a| {
                        a.id == approval_id
                            && a.status == ApprovalStatus::Pending
                            && (running || a.by_message)
                    })
                    .cloned()
            })
            .flatten()
    }

    pub(super) fn close_notices(approval_id: &str, resolution: super::outbound::Resolution) {
        let (closed, from) = {
            let mut state = HUB.lock();
            let (closed, kept) = std::mem::take(&mut state.notices)
                .into_iter()
                .partition::<Vec<_>, _>(|n| n.approval_id == approval_id);
            state.notices = kept;
            let from = if closed.is_empty() {
                None
            } else {
                state
                    .answered
                    .remove(approval_id)
                    .map(|(platform, conversation, _)| (platform, conversation))
            };
            (closed, from)
        };
        for n in closed {
            let text = outcome(resolution, from.as_ref(), n.platform, &n.conversation);
            let platform = n.platform;
            let conversation = n.conversation;
            HUB.enqueue(platform, move || {
                Self::say(platform, &conversation, &text);
            });
        }
    }

    pub(super) fn mute_notices(&self, rest: &str) -> String {
        let (project, id) = match rest.split_once(char::is_whitespace) {
            Some(("project", id)) => (true, id.trim()),
            _ => (false, rest),
        };
        let named = if project {
            self.store().with_settings(|s| {
                s.projects
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| format!("chats in {}", p.name))
            })
        } else {
            self.store()
                .with_chat_as_held(id, |t| format!("\u{201c}{}\u{201d}", t.title))
        };
        let Some(named) = named else {
            return "Press a Mute button under a notice to stop hearing from that chat."
                .to_string();
        };
        let saved = if project {
            self.set_project_notices(id, false)
        } else {
            self.set_chat_notices(id, Some(Notices::Off))
        };
        match saved {
            Ok(()) => {
                format!("No more notices from {named}. Ask to hear from it again to undo this.")
            }
            Err(error) => format!("Patchwork could not mute that: {error}"),
        }
    }

    pub(super) fn resume_at_reset(&self, chat_id: &str) -> String {
        let Some(title) = self
            .store()
            .with_chat_as_held(chat_id, |chat| chat.title.clone())
        else {
            return "Press Continue when it resets under a notice to pick the chat.".to_string();
        };
        match self.resume_at_limit_reset(chat_id) {
            Ok(at) => {
                self.emit(ChatEventEnvelope {
                    chat_id: chat_id.to_string(),
                    event: ChatEvent::OptionsChanged,
                });
                format!(
                    "\u{201c}{title}\u{201d} continues {}.",
                    resets_in(at, now_ms())
                )
            }
            Err(error) => format!("Patchwork could not set that: {error}"),
        }
    }

    pub(crate) fn drop_reset_notices(&self, chat_id: &str) {
        if !self.has_gateway() {
            return;
        }
        // Every turn of every chat asks, so the list is only rewritten when it has some.
        let listed = self.read_list::<ResetNotice>(RESETS);
        if !listed.iter().any(|n| n.chat_id == chat_id) {
            return;
        }
        let mut dropped = Vec::new();
        let changed = self.change_list(RESETS, |list: &mut Vec<ResetNotice>| {
            let (gone, kept) = std::mem::take(list)
                .into_iter()
                .partition(|n| n.chat_id == chat_id);
            *list = kept;
            dropped = gone;
        });
        if let Err(error) = changed {
            log::warn!(error:% = error; "could not forget the usage notices: {{error}}");
        }
        let removals: Vec<_> = dropped
            .into_iter()
            .filter_map(|n| Some((HUB.connector(n.platform)?, n)))
            .collect();
        if removals.is_empty() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("gateway-drop-resets".into())
            .spawn(move || {
                for (connector, n) in removals {
                    if let Err(error) = connector.remove(&n.conversation, &n.message_id) {
                        log::warn!(platform = n.platform.id(), error:% = error; "could not delete a usage notice on {{platform}}: {{error}}");
                    }
                }
            });
        if let Err(error) = spawned {
            log::warn!(error:% = error; "could not start deleting usage notices: {{error}}");
        }
    }

    pub(super) fn heading(&self, chat: &Chat) -> String {
        let project = chat.project_id.as_ref().and_then(|id| {
            self.store().with_settings(|s| {
                s.projects
                    .iter()
                    .find(|p| &p.id == id)
                    .map(|p| p.name.clone())
            })
        });
        match project {
            Some(name) => format!("\u{201c}{}\u{201d} in {name}", chat.title),
            None => format!("\u{201c}{}\u{201d}", chat.title),
        }
    }
}
