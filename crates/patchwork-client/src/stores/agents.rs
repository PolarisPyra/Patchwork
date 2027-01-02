//! The agents a Patchwork offers and the models each one has, loaded as pickers need them.

use std::collections::{HashMap, HashSet};

use patchwork_protocol::app::{AgentInfo, ModelInfo};

/// The agents a Patchwork offers, its default one, and the models loaded so far per agent.
#[derive(Debug, Clone, Default)]
pub struct AgentsStore {
    /// The agents the user turned on, in the Patchwork's order.
    pub list: Vec<AgentInfo>,
    /// The agent new chats start on, by its id, once the settings load.
    pub default_agent: Option<String>,
    /// The model new chats on each agent start with, by agent id, once the settings load.
    pub default_models: HashMap<String, String>,
    /// Whether agents' thoughts show open instead of waiting for a tap, once the settings load.
    pub show_thoughts: bool,
    /// The models each agent offers, by agent id, its default first.
    pub models: HashMap<String, Vec<ModelInfo>>,
    /// Agent ids whose models are on their way.
    pub loading: HashSet<String>,
    /// Agent ids whose model listing failed transiently on this connection (timeout, drop, etc.).
    pub failed: HashSet<String>,
    /// Agent ids whose models the Patchwork could not list, as one too old to know how.
    pub unlisted: HashSet<String>,
}

impl AgentsStore {
    /// The agent a new chat starts on when none is picked: the default, else the first listed.
    #[must_use]
    pub fn fallback(&self) -> Option<&str> {
        self.default_agent
            .as_deref()
            .filter(|id| !id.is_empty())
            .or_else(|| self.list.first().map(|agent| agent.id.as_str()))
    }

    /// The model new chats on agent `id` start with, when one is saved.
    #[must_use]
    pub fn default_model(&self, id: &str) -> Option<&str> {
        self.default_models.get(id).map(String::as_str)
    }

    /// The models agent `id` offers, once loaded.
    #[must_use]
    pub fn models(&self, id: &str) -> Option<&[ModelInfo]> {
        self.models.get(id).map(Vec::as_slice)
    }

    /// Whether agent `id` has a populated model catalog beyond the synthetic `"Default"` entry.
    #[must_use]
    pub fn has_model_catalog(&self, id: &str) -> bool {
        self.models(id)
            .is_some_and(|list| list.iter().any(|model| model.id.is_some()))
    }

    /// Drops transient per-connection model loading and failure markers while keeping cached models.
    pub fn clear_loading(&mut self) {
        self.loading.clear();
        self.failed.clear();
        self.unlisted.clear();
    }

    /// The thinking level saved as model `model`'s default on agent `agent`, once loaded.
    #[must_use]
    pub fn default_effort(&self, agent: &str, model: Option<&str>) -> Option<&str> {
        self.models(agent)?
            .iter()
            .find(|m| m.id.as_deref() == model)?
            .default_effort
            .as_deref()
    }
}
