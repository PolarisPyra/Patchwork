//! The agents new chats start on, and the models each one offers.

use gpui::{App, BorrowAppContext as _};
use patchwork_domain::provider::AgentKind;
use patchwork_protocol::NoParams;
use patchwork_protocol::app::{AgentParams, DefaultEffortParams, DefaultModelParams};
use patchwork_protocol::chats::UpdateChatParams;
use patchwork_protocol::methods::{
    GetSettings, ListAgents, ListModels, SetDefaultEffort, SetDefaultModel, UpdateChat,
};

use crate::session::Session;
use crate::transport::ClientError;

impl Session {
    /// Loads the agents and the default one. A Patchwork without them leaves the pickers empty.
    pub fn load_agents(cx: &mut App) {
        Self::load_agent_list(cx);
        Self::load_settings(cx);
    }

    pub(crate) fn load_agent_list(cx: &mut App) {
        Self::call_then::<ListAgents>(NoParams {}, cx, |session, answer| {
            if let Ok(list) = answer {
                session.agents.list = list;
            }
        });
    }

    pub(crate) fn load_settings(cx: &mut App) {
        let target = Self::get(cx)
            .sync_target
            .as_ref()
            .map(|(generation, versions)| (generation.clone(), versions.settings));
        Self::call_then::<GetSettings>(NoParams {}, cx, move |session, answer| {
            if let Ok(settings) = answer {
                session.agents.default_agent = Some(settings.default_agent);
                session.agents.default_models = settings.default_models;
                session.agents.show_thoughts = settings.show_thoughts;
                session.projects.sort = settings.project_sort;
                if let Some((generation, version)) = target {
                    session.commit_sync(&generation, |cp| cp.settings = Some(version));
                }
            }
        });
    }

    /// Loads the models agent `agent` offers once on this connection if they are neither cached,
    /// in flight, nor previously rejected/failed. Safe to call from reactive session observers.
    pub fn ensure_models(agent: String, cx: &mut App) {
        if agent.is_empty() {
            return;
        }
        let agents = &Self::get(cx).agents;
        if agents.models.contains_key(&agent)
            || agents.loading.contains(&agent)
            || agents.unlisted.contains(&agent)
            || agents.failed.contains(&agent)
        {
            return;
        }
        Self::fetch_models(agent, cx);
    }

    /// Loads the models agent `agent` offers, unless they are loaded or on their way. The API
    /// agent's are loaded again each time, since its providers can change while the app runs, and
    /// an unpopulated catalog (only `"Default"`) is retried so a CLI still warming up heals.
    pub fn load_models(agent: String, cx: &mut App) {
        if agent.is_empty() {
            return;
        }
        let agents = &Self::get(cx).agents;
        let refreshes = agent == AgentKind::Api.identity().id || !agents.has_model_catalog(&agent);
        if (agents.models.contains_key(&agent) && !refreshes) || agents.loading.contains(&agent) {
            return;
        }
        Self::fetch_models(agent, cx);
    }

    /// Loads the models agent `agent` offers again, unless they are on their way, so the
    /// defaults saved on the computer show.
    pub fn refresh_models(agent: String, cx: &mut App) {
        if agent.is_empty() || Self::get(cx).agents.loading.contains(&agent) {
            return;
        }
        Self::fetch_models(agent, cx);
    }

    fn fetch_models(agent: String, cx: &mut App) {
        let generation = {
            let session = Self::get(cx);
            if session.connection.transport.is_none() {
                return;
            }
            session.connection.connection_id
        };
        cx.update_global::<Self, _>(|session, _| {
            session.agents.failed.remove(&agent);
            session.agents.loading.insert(agent.clone());
        });
        let params = AgentParams {
            agent: agent.clone(),
        };
        Self::call_then::<ListModels>(params, cx, move |session, answer| {
            if session.connection.connection_id != generation {
                return;
            }
            session.agents.loading.remove(&agent);
            match answer {
                Ok(models) => {
                    session.agents.unlisted.remove(&agent);
                    session.agents.failed.remove(&agent);
                    session.agents.models.insert(agent, models);
                }
                Err(ClientError::Rpc(_)) => {
                    session.agents.unlisted.insert(agent);
                }
                Err(_) => {
                    session.agents.failed.insert(agent);
                }
            }
        });
    }

    /// Picks the agent and model the chat being drafted is made on.
    pub fn pick_draft_model(agent: String, model: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            if let Some(draft) = session.chats.draft.as_mut() {
                draft.agent = Some(agent);
                draft.model = model;
                draft.effort = None;
            }
        });
    }

    /// Moves chat `chat_id` to `agent` and `model`. The list shows it at once, and a refusal
    /// loads the chats again.
    pub fn set_chat_model(chat_id: String, agent: String, model: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            let saved = session
                .agents
                .default_effort(&agent, model.as_deref())
                .map(String::from);
            session.chats.update(&chat_id, |c| {
                if saved.is_some() || c.agent != agent || c.model != model {
                    c.effort.clone_from(&saved);
                }
                c.agent.clone_from(&agent);
                c.model.clone_from(&model);
            });
        });
        let params = UpdateChatParams {
            chat_id,
            agent: Some(agent),
            model,
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }

    /// Makes agent `agent` and model `model` what new chats start on, on every device; `None`
    /// for the agent's own default. The draft follows it.
    pub fn set_default_model(agent: String, model: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.agents.default_agent = Some(agent.clone());
            match &model {
                Some(model) => {
                    session
                        .agents
                        .default_models
                        .insert(agent.clone(), model.clone());
                }
                None => {
                    session.agents.default_models.remove(&agent);
                }
            }
            if let Some(draft) = session.chats.draft.as_mut() {
                draft.agent = None;
                draft.model = None;
                draft.effort = None;
            }
        });
        let params = DefaultModelParams { agent, model };
        Self::change::<SetDefaultModel>(params, cx);
    }

    /// Saves `effort` as the thinking level new chats on model `model` of agent `agent` start
    /// with, or forgets it when `None`.
    pub fn set_default_effort(agent: String, model: String, effort: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            if let Some(models) = session.agents.models.get_mut(&agent)
                && let Some(entry) = models
                    .iter_mut()
                    .find(|m| m.id.as_deref() == Some(model.as_str()))
            {
                entry.default_effort.clone_from(&effort);
            }
        });
        let params = DefaultEffortParams {
            agent,
            model,
            effort,
        };
        Self::change::<SetDefaultEffort>(params, cx);
    }

    /// Picks the thinking level the chat being drafted is made with; `None` for the model's
    /// default.
    pub fn pick_draft_effort(effort: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            if let Some(draft) = session.chats.draft.as_mut() {
                draft.effort = effort;
            }
        });
    }

    /// Sets chat `chat_id`'s thinking level, `None` for its agent's default. The list shows it
    /// at once, and a refusal loads the chats again.
    pub fn set_chat_effort(chat_id: String, effort: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session
                .chats
                .update(&chat_id, |c| c.effort.clone_from(&effort));
        });
        let params = UpdateChatParams {
            chat_id,
            effort: Some(effort.unwrap_or_default()),
            ..Default::default()
        };
        Self::change::<UpdateChat>(params, cx);
    }
}
