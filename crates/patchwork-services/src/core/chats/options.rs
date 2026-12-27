//! What a chat runs with: its model, access, effort and compact window.

use crate::core::Error;
use crate::core::provider::AgentKind;
use crate::core::chats::AccessMode;
use patchwork_domain::chats::ModelChoice;
use crate::core::Core;
use std::sync::Arc;

use super::lifecycle::note;

impl Core {
    /// Whether chat `id` has any messages and the newest non-queued message's `created_at`,
    /// reading only the held (light) chat unless queued messages could hide an older sent one.
    fn chat_message_recency(&self, id: &str) -> (bool, Option<u64>) {
        let (has_messages, last_sent_at, needs_whole) = self
            .store
            .with_chat_as_held(id, |t| {
                let has_messages = !t.messages.is_empty();
                let last_sent_at = t
                    .messages
                    .iter()
                    .filter(|m| !m.queued)
                    .map(|m| m.created_at)
                    .max();
                let needs_whole = has_messages && last_sent_at.is_none();
                (has_messages, last_sent_at, needs_whole)
            })
            .unwrap_or((false, None, false));
        let last_sent_at = if needs_whole {
            self.store
                .with_chat(id, |t| {
                    t.messages
                        .iter()
                        .filter(|m| !m.queued)
                        .map(|m| m.created_at)
                        .max()
                })
                .flatten()
        } else {
            last_sent_at
        };
        (has_messages, last_sent_at)
    }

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
        let (chat_agent, chat_model, chat_effort, has_compact_window) = self
            .store
            .with_chat_as_held(id, |chat| {
                (
                    chat.agent,
                    chat.model.clone(),
                    chat.effort.clone(),
                    chat.compact_window.is_some(),
                )
            })
            .ok_or(super::NOT_FOUND)?;
        if chat_agent != agent && self.runner.is_running(id) {
            return Err("The agent can't change while a reply is running".into());
        }
        let saved = self
            .settings()
            .tokens
            .default_effort(agent, model.as_deref())
            .map(String::from);
        if chat_agent == agent && chat_model == model && (saved.is_none() || saved == chat_effort) {
            return Ok(());
        }
        let effort = if chat_agent == agent && chat_model == model {
            saved.or(chat_effort)
        } else {
            saved
        };
        let live = self
            .runner
            .set_choice(id, agent, model.as_deref(), effort.as_deref());
        let model_changed = chat_agent != agent || chat_model != model;
        self.switch_agent(id, chat_agent, chat_model.as_deref(), agent, model, effort)?;
        if model_changed && has_compact_window {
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

    /// Saves `agent`, `model` and, when given, `effort` as what chat `id` runs with, and notes it.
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
        id: &str,
        current_agent: AgentKind,
        current_model: Option<&str>,
        agent: AgentKind,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<(), Error> {
        let shown = format!(
            "agent {agent:?}, model {}, effort {}",
            model.as_deref().unwrap_or("default"),
            effort.as_deref().unwrap_or("default")
        );
        let switched = current_agent != agent;
        let model_changed = switched || current_model != model.as_deref();
        let to = ModelChoice {
            agent,
            model: model.clone(),
            effort: effort.clone(),
        };
        let save = |forget: &[String]| -> Result<(), Error> {
            let (has_messages, last_sent_at) = self.chat_message_recency(id);
            self.store
                .change_metadata(id, forget, |t| {
                    if t.agent != current_agent || t.model.as_deref() != current_model {
                        return Err(
                            "The chat model changed during this request. Choose the model again."
                                .into(),
                        );
                    }
                    t.note_model_change_since(to, crate::core::system::now_ms(), last_sent_at);
                    t.agent = agent;
                    t.model = model;
                    t.effort = effort;
                    if model_changed {
                        t.compact_window = None;
                    }
                    if switched {
                        t.session_id = None;
                        t.context_pending = t.context_pending || has_messages;
                    }
                    Ok(())
                })?
                .ok_or(super::NOT_FOUND)?;
            Ok(())
        };
        if switched {
            self.runner.between_turns(id, || {
                if self.in_cli(id) {
                    self.bring_back_from_cli(id)?;
                }
                self.runner.replace_idle(id);
                self.replace_limit_wait(id, |limit| {
                    save(&[
                        limit,
                        super::resume_point_key(id),
                        crate::core::orchestration::goal::own_key(id),
                    ])
                })
            })?;
        } else {
            save(&[])?;
        }
        note(id, shown);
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
                if mode.rank() < previous.rank() && self.runner.is_running(id) {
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
        let (agent, model, current_effort) = self
            .store
            .with_chat_as_held(id, |chat| {
                (chat.agent, chat.model.clone(), chat.effort.clone())
            })
            .ok_or(super::NOT_FOUND)?;
        let (_, last_sent_at) = self.chat_message_recency(id);
        self.store.try_update_chat_metadata(id, |t| {
            let to = ModelChoice {
                effort: effort.map(String::from),
                ..t.choice()
            };
            t.note_model_change_since(to, crate::core::system::now_ms(), last_sent_at);
            t.effort = effort.map(String::from);
        })?;
        // An idle agent that cannot change effort was started with the old one.
        if current_effort.as_deref() != effort {
            note(id, format!("effort {}", effort.unwrap_or("default")));
            let live = self.runner.set_choice(id, agent, model.as_deref(), effort);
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
