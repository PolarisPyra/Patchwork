//! The replies a report counts: those in the chats there are, and those the ledger kept as their
//! chat was deleted or the reply undone.

use std::collections::{HashMap, HashSet};

use crate::core::Core;
use crate::core::provider::AgentKind;
use crate::core::chats::{Chat, TokenUsage};

use super::prices::turn_model;
use super::types::ReplyCost;

/// The chat fields a `ReplyCost` needs, all present on a light chat.
struct ChatCostMeta {
    id: String,
    title: String,
    project_id: Option<String>,
    agent: AgentKind,
    model: Option<String>,
}

impl ChatCostMeta {
    fn from_chat(chat: &Chat) -> Self {
        Self {
            id: chat.id.clone(),
            title: chat.title.clone(),
            project_id: chat.project_id.clone(),
            agent: chat.agent,
            model: chat.model.clone(),
        }
    }

    fn as_ref(&self) -> ChatCostRef<'_> {
        ChatCostRef {
            id: &self.id,
            title: &self.title,
            project_id: self.project_id.as_deref(),
            agent: self.agent,
            model: self.model.as_deref(),
        }
    }
}

/// Borrowed view of the chat fields a `ReplyCost` needs.
#[derive(Clone, Copy)]
struct ChatCostRef<'a> {
    id: &'a str,
    title: &'a str,
    project_id: Option<&'a str>,
    agent: AgentKind,
    model: Option<&'a str>,
}

impl<'a> ChatCostRef<'a> {
    fn from_chat(chat: &'a Chat) -> Self {
        Self {
            id: &chat.id,
            title: &chat.title,
            project_id: chat.project_id.as_deref(),
            agent: chat.agent,
            model: chat.model.as_deref(),
        }
    }
}

/// Resolves the model a chat ran on, asking each agent's configuration once.
struct Models {
    defaults: HashMap<AgentKind, String>,
    configured: HashMap<AgentKind, Option<String>>,
}

impl Models {
    fn of(&mut self, agent: AgentKind, model: Option<&str>) -> Option<String> {
        if let Some(model) = model {
            return Some(model.to_owned());
        }
        if let Some(model) = self.defaults.get(&agent) {
            return Some(model.clone());
        }
        self.configured
            .entry(agent)
            .or_insert_with(|| turn_model(agent, None))
            .clone()
    }
}

impl Core {
    fn models(&self) -> Models {
        Models {
            defaults: self.store.settings().tokens.default_models,
            configured: HashMap::new(),
        }
    }

    fn project_names(&self) -> HashMap<String, String> {
        self.store
            .settings()
            .projects
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect()
    }

    /// Every reply with token counts, live or kept, and the ids of the chats there still are.
    pub(super) fn counted_replies(&self) -> (Vec<ReplyCost>, HashSet<String>) {
        let names = self.project_names();
        let mut models = self.models();
        let mut usage = self.store.usage_by_chat();
        let (mut replies, open) = self.store.with_chats(|chats| {
            let open: HashSet<String> = chats.iter().map(|t| t.id.clone()).collect();
            let replies: Vec<ReplyCost> = chats
                .iter()
                .flat_map(|t| {
                    let used = usage.remove(&t.id).unwrap_or_default();
                    replies_of(ChatCostRef::from_chat(t), used, &names, &mut models)
                })
                .collect();
            (replies, open)
        });
        let live: HashSet<&str> = replies.iter().map(|r| r.message_id.as_str()).collect();
        let kept: Vec<ReplyCost> = self
            .store
            .reply_costs()
            .into_iter()
            .filter(|r| !live.contains(r.message_id.as_str()))
            .collect();
        replies.extend(kept);
        (replies, open)
    }

    /// Keeps the costs of a chat's replies from the `from`th message on, before they are
    /// deleted, so the totals still count them.
    pub(crate) fn keep_reply_costs(&self, chat_id: &str, from: usize) {
        let Some(meta) = self
            .store
            .with_chat_as_held(chat_id, ChatCostMeta::from_chat)
        else {
            return;
        };
        let used = self.store.chat_usage(chat_id, from);
        if used.is_empty() {
            return;
        }
        let rows = replies_of(
            meta.as_ref(),
            used,
            &self.project_names(),
            &mut self.models(),
        );
        if rows.is_empty() {
            return;
        }
        if let Err(e) = self.store.save_reply_costs(&rows) {
            log::warn!(error:% = e; "could not keep the costs of deleted replies: {{error}}");
        }
    }

    /// Keeps the costs of every reply in `chat_ids`, before those chats are deleted, in a single
    /// batched read and transaction.
    pub(crate) fn keep_chats_reply_costs<S: AsRef<str>>(&self, chat_ids: &[S]) {
        if chat_ids.is_empty() {
            return;
        }
        let wanted: HashSet<&str> = chat_ids.iter().map(AsRef::as_ref).collect();
        let metas: Vec<ChatCostMeta> = self.store.with_chats(|chats| {
            chats
                .iter()
                .filter(|t| wanted.contains(t.id.as_str()))
                .map(|t| ChatCostMeta::from_chat(t))
                .collect()
        });
        if metas.is_empty() {
            return;
        }
        let mut usage = self.store.chats_usage(chat_ids);
        if usage.values().all(Vec::is_empty) {
            return;
        }
        let names = self.project_names();
        let mut models = self.models();
        let mut rows = Vec::new();
        for meta in &metas {
            if let Some(used) = usage.remove(&meta.id) {
                rows.extend(replies_of(meta.as_ref(), used, &names, &mut models));
            }
        }
        if rows.is_empty() {
            return;
        }
        if let Err(e) = self.store.save_reply_costs(&rows) {
            log::warn!(error:% = e; "could not keep the costs of deleted replies: {{error}}");
        }
    }
}

/// The costs of `used`, the replies of `chat` with token counts as `(message id, when, usage)`.
fn replies_of(
    chat: ChatCostRef<'_>,
    used: Vec<(String, u64, TokenUsage)>,
    names: &HashMap<String, String>,
    models: &mut Models,
) -> Vec<ReplyCost> {
    if used.is_empty() {
        return Vec::new();
    }
    let model = models.of(chat.agent, chat.model);
    let project = chat.project_id.and_then(|id| names.get(id)).cloned();
    used.into_iter()
        .map(|(message_id, at, usage)| ReplyCost {
            message_id,
            chat_id: chat.id.to_owned(),
            title: chat.title.to_owned(),
            project: project.clone(),
            agent: chat.agent,
            model: model.clone(),
            at,
            usage,
        })
        .collect()
}
