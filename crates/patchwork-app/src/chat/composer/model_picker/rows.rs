//! The models the menu offers: each agent's, current ones before older ones, and the starred
//! ones kept across restarts.

use gpui::prelude::*;
use patchwork_client::local::core::Core;
use patchwork_domain::provider::{AgentKind, ModelOption};
use patchwork_ui::logos::{AGENT_KINDS, agent_label, api_model_place, api_provider_name};

use crate::chat::composer::Composer;

/// Where the starred models are kept, as `agent:model` keys.
const FAVORITES_KEY: &str = "patchwork-model-favorites";

/// A model in the menu: its agent, the option, and its `agent:model` key.
#[derive(Clone)]
pub struct ModelRow {
    pub kind: AgentKind,
    pub item: ModelOption,
    pub key: String,
}

#[must_use]
pub fn row_key(kind: AgentKind, item: &ModelOption) -> String {
    format!(
        "{}:{}",
        agent_label(kind).to_lowercase(),
        item.id.as_deref().unwrap_or("default")
    )
}

pub fn read_favorites(core: &Core) -> Vec<String> {
    core.state(FAVORITES_KEY)
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

fn save_favorites(core: &Core, favorites: &[String]) {
    let saved = serde_json::to_string(favorites)
        .map_err(|e| e.to_string().into())
        .and_then(|json| core.set_state(FAVORITES_KEY, &json));
    if let Err(e) = saved {
        log::warn!(error:% = e; "could not save the favorite models: {{error}}");
    }
}

/// The provider an API model is served by, shown muted beside its name.
pub(super) fn provider_of(item: &ModelOption) -> Option<String> {
    let id = item.id.as_deref()?;
    Some(
        [
            Some(api_provider_name(id).unwrap_or_else(|| "API".to_string())),
            api_model_place(id),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · "),
    )
}

impl Composer {
    pub(super) fn recent_models(&self, agents: &[AgentKind], cx: &gpui::App) -> Vec<ModelRow> {
        if agents.len() < 2 {
            return Vec::new();
        }
        let mut usage = std::collections::HashMap::new();
        for chat in patchwork_client::AppState::get(cx).chats.iter() {
            if chat.archived_at.is_some() || !agents.contains(&chat.agent) {
                continue;
            }
            if let Some(message) = chat.messages.last() {
                let last = usage
                    .entry((chat.agent, chat.model.as_deref()))
                    .or_insert(0);
                *last = (*last).max(message.created_at);
            }
        }
        let mut recent: Vec<_> = agents
            .iter()
            .flat_map(|&kind| self.rows_of(kind))
            .filter(|row| !self.favorites.contains(&row.key) && !row.item.is_legacy)
            .filter_map(|row| {
                let last = *usage.get(&(row.kind, row.item.id.as_deref()))?;
                Some((last, row))
            })
            .collect();
        recent.sort_by_key(|(last, _)| std::cmp::Reverse(*last));
        recent.into_iter().take(5).map(|(_, row)| row).collect()
    }

    /// `kind`'s models, its CLI default first and its legacy models last.
    pub(super) fn rows_of(&self, kind: AgentKind) -> Vec<ModelRow> {
        let mut rows: Vec<ModelRow> = self
            .models_of(kind)
            .unwrap_or_default()
            .iter()
            .map(|item| ModelRow {
                kind,
                key: row_key(kind, item),
                item: item.clone(),
            })
            .collect();
        // A stable sort, so each agent's own order holds within current and legacy models.
        rows.sort_by_key(|row| row.item.is_legacy);
        rows
    }

    /// The starred models that `agents` still offer, in the agents' order.
    pub(super) fn starred(&self, agents: &[AgentKind]) -> Vec<ModelRow> {
        agents
            .iter()
            .flat_map(|&kind| self.rows_of(kind))
            .filter(|row| self.favorites.contains(&row.key))
            .collect()
    }

    pub(crate) fn toggle_favorite(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.favorites.iter().position(|f| f == key) {
            self.favorites.remove(i);
        } else {
            self.favorites.push(key.to_string());
        }
        let core = std::sync::Arc::clone(patchwork_client::AppState::get(cx).core());
        let favorites = self.favorites.clone();
        cx.background_spawn(async move { save_favorites(&core, &favorites) })
            .detach();
        cx.notify();
    }

    pub(crate) fn model_catalog(
        &self,
        cx: &gpui::App,
    ) -> (Vec<ModelRow>, Vec<String>, AgentKind, Option<String>) {
        let picks = self.picks(cx);
        let agents = picker_agents(
            &crate::chat::composer::draft::offered(picks.agent, cx),
            picks.agent,
        );
        let rows = agents
            .into_iter()
            .flat_map(|kind| self.rows_of(kind))
            .collect();
        (rows, self.favorites.clone(), picks.agent, picks.model)
    }

    pub(crate) fn select_model(
        &mut self,
        kind: AgentKind,
        model: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.commit(crate::chat::composer::menus::Pick::Model(kind, model), cx);
        cx.notify();
    }
}

/// The agents a model can come from, in the menus' order.
#[must_use]
pub fn ordered(agents: &[AgentKind]) -> Vec<AgentKind> {
    AGENT_KINDS
        .into_iter()
        .filter(|k| agents.contains(k))
        .collect()
}

/// The agents the menu lists: `agents`, or the chat's own agent when none is set up.
pub(in crate::chat::composer) fn picker_agents(
    agents: &[AgentKind],
    own: AgentKind,
) -> Vec<AgentKind> {
    if agents.is_empty() {
        vec![own]
    } else {
        agents.to_vec()
    }
}
