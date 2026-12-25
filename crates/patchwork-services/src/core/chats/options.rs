//! What a chat runs with: its model, access, effort and compact window.

use crate::core::Error;
use crate::core::provider::AgentKind;
use crate::core::chats::{AccessMode, Chat};
use patchwork_domain::chats::ModelChoice;
use crate::core::Core;
use std::sync::Arc;

use super::lifecycle::note;

impl Core {
    /// Sets the chat's model. Claude accepts a same-agent model change during a reply; a new
    /// agent is given the conversation so far at its first turn.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown, its agent would change while a reply runs, or
    /// the change cannot be saved.
    pub(crate) fn set_chat_model(
        &self,
        id: &str,
        agent: AgentKind,
        model: Option<String>,
    ) -> Result<(), Error> {
        let chat = self.chat(id)?;
        if chat.agent != agent && self.runner.is_running(id) {
            return Err("The agent can't change while a reply is running".into());
        }
        let saved = self
            .settings()
            .tokens
            .default_effort(agent, model.as_deref())
            .map(String::from);
        if chat.agent == agent && chat.model == model && (saved.is_none() || saved == chat.effort) {
            return Ok(());
        }
        let effort = if chat.agent == agent && chat.model == model {
            saved.or_else(|| chat.effort.clone())
        } else {
            saved
        };
        let live = self
            .runner
            .set_choice(id, agent, model.as_deref(), effort.as_deref());
        let model_changed = chat.agent != agent || chat.model != model;
        self.switch_agent(&chat, agent, model, effort)?;
        if model_changed && chat.compact_window.is_some() {
            let tokens = self.store.settings().tokens;
            self.runner
                .set_compact_window(id, tokens.compact_window(agent));
        }
        // An idle agent that cannot change models was started with the old one.
        if !live {
            self.runner.retire_idle(id);
        }
        Ok(())
    }

    /// Saves `agent`, `model` and, when given, `effort` as what `chat` runs with, and notes it.
    ///
    /// An undone or forked Claude chat kept its Claude session to resume; another agent is given
    /// the conversation as a transcript instead, so a new agent drops the session and is told
    /// the conversation at its first turn. A wait for the old agent's usage limit is dropped.
    ///
    /// # Errors
    ///
    /// Returns an error when the change cannot be saved.
    pub(super) fn switch_agent(
        &self,
        chat: &Chat,
        agent: AgentKind,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<(), Error> {
        let shown = format!(
            "agent {agent:?}, model {}, effort {}",
            model.as_deref().unwrap_or("default"),
            effort.as_deref().unwrap_or("default")
        );
        let switched = chat.agent != agent;
        let model_changed = switched || chat.model != model;
        if switched {
            self.set_resume_point(&chat.id, None)?;
            self.cancel_limit_resume(&chat.id)?;
        }
        let to = ModelChoice {
            agent,
            model: model.clone(),
            effort: effort.clone(),
        };
        self.store.update_chat(&chat.id, |t| {
            t.note_model_change(to, crate::core::system::now_ms());
            t.agent = agent;
            t.model = model;
            t.effort = effort;
            if model_changed {
                t.compact_window = None;
            }
            if switched {
                t.session_id = None;
                t.context_pending = t.context_pending || !t.messages.is_empty();
            }
        })?;
        note(&chat.id, shown);
        Ok(())
    }

    /// Sets the chat's access mode, which its running reply follows from now on.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the change cannot be saved.
    pub(crate) fn set_chat_access_mode(
        self: &Arc<Self>,
        id: &str,
        mode: AccessMode,
    ) -> Result<(), Error> {
        let (previous, session_id) = self.store.update_chat_metadata(id, |t| {
            (
                std::mem::replace(&mut t.access_mode, mode),
                t.session_id.clone(),
            )
        })?;
        if previous != mode {
            note(id, format!("{mode:?} access"));
            if !self.runner.set_access_mode(self, id, mode) {
                if access_rank(mode) < access_rank(previous) && self.runner.is_running(id) {
                    self.runner.interrupt(id, session_id.as_deref());
                } else {
                    self.runner.retire_idle(id);
                }
            }
        }
        Ok(())
    }

    /// Claude applies effort changes during a reply; other agents use them from the next turn.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the change cannot be saved.
    pub(crate) fn set_chat_effort(&self, id: &str, effort: Option<&str>) -> Result<(), Error> {
        let chat = self.chat(id)?;
        self.store.update_chat(id, |t| {
            let to = ModelChoice {
                effort: effort.map(String::from),
                ..t.choice()
            };
            t.note_model_change(to, crate::core::system::now_ms());
            t.effort = effort.map(String::from);
        })?;
        // An idle agent that cannot change effort was started with the old one.
        if chat.effort.as_deref() != effort {
            note(id, format!("effort {}", effort.unwrap_or("default")));
            let live = self
                .runner
                .set_choice(id, chat.agent, chat.model.as_deref(), effort);
            if !live {
                self.runner.retire_idle(id);
            }
        }
        Ok(())
    }

    /// Takes effect from the chat's next turn, or the API agent's next step. None follows
    /// Settings → Tokens.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the change cannot be saved.
    pub fn set_chat_compact_window(&self, id: &str, window: Option<u64>) -> Result<(), Error> {
        let (previous, agent) = self.store.update_chat_metadata(id, |t| {
            (std::mem::replace(&mut t.compact_window, window), t.agent)
        })?;
        // An idle agent was started with the old setting.
        if previous != window {
            note(id, format!("compact window {window:?}"));
            self.runner.retire_idle(id);
            let tokens = self.store.settings().tokens;
            self.runner
                .set_compact_window(id, window.unwrap_or_else(|| tokens.compact_window(agent)));
        }
        Ok(())
    }
}

/// Refuses a change of agent once the conversation has started, since its session belongs to
/// one CLI. An imported chat has no session yet, so it can take any agent until its first turn.
///
/// # Errors
///
/// Returns an error when `agent` differs from the chat's and the conversation has started.
pub(super) fn can_switch(chat: &Chat, agent: AgentKind) -> Result<(), Error> {
    if chat.agent != agent && !chat.messages.is_empty() && !chat.context_pending {
        return Err("The agent can't change after the conversation has started".into());
    }
    Ok(())
}

fn access_rank(mode: AccessMode) -> u8 {
    match mode {
        AccessMode::Supervised => 0,
        AccessMode::AutoAcceptEdits => 1,
        AccessMode::Auto => 2,
        AccessMode::FullAccess => 3,
    }
}
