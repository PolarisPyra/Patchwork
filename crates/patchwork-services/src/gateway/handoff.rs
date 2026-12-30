//! What the task list shows of the chat apps on each chat now, and the
//! conversations a chat's notices go to.

use std::collections::HashMap;

use super::platform::Platform;
use super::types::{ChatApps, ChatPlace, Status};
use crate::core::Core;
use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::platform::now_ms;
use crate::core::chats::tools::last_active;
use crate::core::chats::{Standing, Chat};
use crate::gateway::hub::HUB;

/// The most chats a turn is told about.
const RECENT: usize = 8;

/// How long a chat that is neither replying nor waiting stays in what a turn is told, in
/// milliseconds.
const RECENT_MS: u64 = 24 * 60 * 60 * 1000;

/// How long the chat an agent last worked with is still what "it" means, in milliseconds.
const SUBJECT_MS: u64 = 30 * 60 * 1000;

/// How long ago something happened, given the milliseconds since, as "5 min ago".
fn ago(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "just now".to_string(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => format!("{} d ago", minutes / 1440),
    }
}

impl Core {
    #[must_use]
    pub fn chat_chat_apps(&self) -> HashMap<String, ChatApps> {
        let mut apps: HashMap<String, ChatApps> = HashMap::new();
        let (visiting, used) = {
            let state = HUB.lock();
            (state.visiting.clone(), state.used.clone())
        };
        for binding in self.bindings() {
            let shown = visiting
                .get(&binding.chat_id)
                .unwrap_or(&binding.chat_id)
                .clone();
            let apps = apps.entry(shown).or_default();
            apps.used_at = apps.used_at.max(used.get(&binding.chat_id).copied());
            apps.conversations.push(binding);
        }
        apps
    }

    #[must_use]
    pub fn chat_places(&self) -> Vec<ChatPlace> {
        let connected: Vec<Platform> = HUB
            .lock()
            .statuses
            .iter()
            .filter(|(_, status)| matches!(status, Status::Connected(_)))
            .map(|(platform, _)| *platform)
            .collect();
        let mut places: Vec<ChatPlace> = Vec::new();
        for paired in self.pairings() {
            let Some(conversation) = paired.conversation else {
                continue;
            };
            let known = places
                .iter()
                .any(|p| p.platform == paired.platform && p.conversation == conversation);
            if connected.contains(&paired.platform) && !known {
                places.push(ChatPlace {
                    platform: paired.platform,
                    conversation,
                    name: paired.name,
                });
            }
        }
        places.sort_by_key(|p| p.platform);
        places
    }

    pub fn stop_continuing_on_chat(&self, platform: Platform, conversation: &str) {
        let title = self
            .bound_chat(platform, conversation)
            .and_then(|id| self.store().with_chat_as_held(&id, |t| t.title.clone()));
        self.bind_conversation(platform, conversation, None);
        if let Some(title) = title {
            Self::say(
                platform,
                conversation,
                &format!(
                    "Stopped continuing \u{201c}{title}\u{201d} here. Send a message to start a new chat."
                ),
            );
        }
    }
}

impl Core {
    pub(crate) fn chat_app_visits(&self, caller: &str, target: &str) {
        if !self.has_gateway() {
            return;
        }
        if self.bound_conversations(caller).is_empty() {
            return;
        }
        let before = {
            let mut state = HUB.lock();
            state.record_subject(caller.to_string(), target.to_string(), now_ms());
            let prev = state
                .visiting
                .insert(caller.to_string(), target.to_string());
            if prev.as_deref() != Some(target) {
                HUB.bump_version();
            }
            prev
        };
        if before.as_deref() == Some(target) {
            return;
        }
        self.chat_apps_changed(&[Some(caller), before.as_deref(), Some(target)]);
    }

    pub(crate) fn chat_app_context(&self, chat_id: &str, text: String) -> String {
        if !self.has_gateway() {
            return text;
        }
        if self.bound_conversations(chat_id).is_empty() {
            return text;
        }
        let busy = |t: &Chat| self.turn_live(&t.id);
        let mut conversations: Vec<Chat> = self
            .store()
            .chats()
            .into_iter()
            .filter(|t| t.id != chat_id && t.parent.is_none() && t.archived_at.is_none())
            .collect();
        if conversations.is_empty() {
            return text;
        }
        conversations.sort_by_key(|t| std::cmp::Reverse((busy(t), last_active(t))));
        let now = now_ms();
        let line = |t: &Chat| {
            let state = match t.standing() {
                Standing::Waiting => "waiting for an answer",
                _ if busy(t) => "replying",
                Standing::Working => "replying",
                Standing::Failed => "failed",
                Standing::Done => "done",
            };
            format!(
                "{}, {state}, {} (chat_id {})",
                self.heading(t),
                ago(now.saturating_sub(last_active(t))),
                t.id
            )
        };
        // A chat worked with a while ago is no longer what "it" means, so a late "stop that"
        // has to name its chat.
        let subject = HUB.lock().subject.get(chat_id).cloned();
        let last = subject
            .filter(|(_, at)| now.saturating_sub(*at) < SUBJECT_MS)
            .and_then(|(id, _)| conversations.iter().find(|t| t.id == id))
            .map(|t| {
                format!(
                    "The chat you last worked with here: {}. A request that says it or that, \
                     or names no chat, means this one.\n",
                    line(t)
                )
            })
            .unwrap_or_default();
        let rows: Vec<String> = conversations
            .iter()
            .filter(|t| {
                busy(t)
                    || t.standing() == Standing::Waiting
                    || now.saturating_sub(last_active(t)) < RECENT_MS
            })
            .take(RECENT)
            .map(|t| format!("- {}", line(t)))
            .collect();
        format!(
            "{text}\n\n<patchwork-now>\nReply in about 250 characters unless more is vital. \
             Patchwork's chats of the last day, the ones replying first; list_chats has the \
             rest. When the person names one loosely, pick it from here and use its chat_id; \
             ask which only when two fit equally well or none is named.\n{last}{}\n\
             </patchwork-now>",
            rows.join("\n")
        )
    }

    pub(super) fn chat_app_returns(&self, caller: &str) {
        let before = HUB.lock().visiting.remove(caller);
        if let Some(before) = before {
            HUB.bump_version();
            self.chat_apps_changed(&[Some(caller), Some(&before)]);
        }
    }

    pub(super) fn chat_app_used(&self, chat_id: &str) {
        HUB.lock().record_used(chat_id.to_string(), now_ms());
        HUB.bump_version();
        self.chat_apps_changed(&[Some(chat_id)]);
    }

    pub(super) fn chat_apps_changed(&self, chats: &[Option<&str>]) {
        for chat_id in chats.iter().flatten() {
            self.emit(ChatEventEnvelope {
                chat_id: (*chat_id).to_string(),
                event: ChatEvent::ChatAppsChanged,
            });
        }
    }
}
