//! The agents new chats start on, and the models each one offers.

// Rust guideline compliant 2026-10-09

use gpui::{App, BorrowAppContext as _};
use patchwork_model::provider::AgentKind;
use patchwork_protocol::NoParams;
use patchwork_protocol::app::AgentParams;
use patchwork_protocol::chats::UpdateChatParams;
use patchwork_protocol::methods::{GetSettings, ListAgents, ListModels, UpdateChat};

use crate::session::Session;

impl Session {
    /// Loads the agents and the default one. A Patchwork without them leaves the pickers empty.
    pub fn load_agents(cx: &mut App) {
        Self::call_then::<ListAgents>(NoParams {}, cx, |session, answer| {
            if let Ok(list) = answer {
                session.agents.list = list;
            }
        });
        Self::call_then::<GetSettings>(NoParams {}, cx, |session, answer| {
            if let Ok(settings) = answer {
                session.agents.default_agent = Some(settings.default_agent);
            }
        });
    }

    /// Loads the models agent `agent` offers, unless they are loaded or on their way. The API
    /// agent's are loaded again each time, since its providers can change while the app runs.
    pub fn load_models(agent: String, cx: &mut App) {
        let agents = &Self::get(cx).agents;
        let refreshes = agent == AgentKind::Api.identity().id;
        if (agents.models.contains_key(&agent) && !refreshes) || agents.loading.contains(&agent) {
            return;
        }
        cx.update_global::<Self, _>(|session, _| {
            session.agents.loading.insert(agent.clone());
        });
        let params = AgentParams {
            agent: agent.clone(),
        };
        Self::call_then::<ListModels>(params, cx, move |session, answer| {
            session.agents.loading.remove(&agent);
            match answer {
                Ok(models) => {
                    session.agents.unlisted.remove(&agent);
                    session.agents.models.insert(agent, models);
                }
                Err(_) => {
                    session.agents.unlisted.insert(agent);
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
            }
        });
    }

    /// Moves chat `chat_id` to `agent` and `model`. The list shows it at once, and a refusal
    /// loads the chats again.
    pub fn set_chat_model(chat_id: String, agent: String, model: Option<String>, cx: &mut App) {
        cx.update_global::<Self, _>(|session, _| {
            session.chats.update(&chat_id, |c| {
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
}
