//! The agents a Patchwork offers and the models each one has, loaded as pickers need them.

// Rust guideline compliant 2026-10-09

use std::collections::{HashMap, HashSet};

use patchwork_protocol::app::{AgentInfo, ModelInfo};

/// The agents a Patchwork offers, its default one, and the models loaded so far per agent.
#[derive(Debug, Clone, Default)]
pub struct AgentsStore {
    /// The agents the user turned on, in the Patchwork's order.
    pub list: Vec<AgentInfo>,
    /// The agent new chats start on, by its id, once the settings load.
    pub default_agent: Option<String>,
    /// The models each agent offers, by agent id, its default first.
    pub models: HashMap<String, Vec<ModelInfo>>,
    /// Agent ids whose models are on their way.
    pub loading: HashSet<String>,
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

    /// The models agent `id` offers, once loaded.
    #[must_use]
    pub fn models(&self, id: &str) -> Option<&[ModelInfo]> {
        self.models.get(id).map(Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str) -> AgentInfo {
        AgentInfo {
            id: id.into(),
            name: id.into(),
            installed: true,
            version: None,
            signed_in: None,
            path: None,
        }
    }

    #[test]
    fn the_default_agent_comes_before_the_first_listed() {
        let mut store = AgentsStore {
            list: vec![agent("codex"), agent("claude")],
            ..AgentsStore::default()
        };
        assert_eq!(store.fallback(), Some("codex"));
        store.default_agent = Some("claude".into());
        assert_eq!(store.fallback(), Some("claude"));
        store.default_agent = Some(String::new());
        assert_eq!(store.fallback(), Some("codex"));
    }
}
