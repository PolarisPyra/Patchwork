//! Creating, forking, clearing and deleting chats.

// Rust guideline compliant 2026-10-09

use crate::core::chats::{ChatExt};
use std::sync::Arc;
use crate::core::Error;
use crate::core::provider::AgentKind;
use crate::core::system::{now_ms, new_id};
use crate::core::chats::{AccessMode, AgentPick, Message, ResumePoint, Chat};
use crate::core::logging::CHAT_LOG;
use crate::core::settings::{LogLevel, Settings};
use crate::core::Core;

/// The options for a new task or chat, as the desktop app sends them.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewChat {
    /// Chosen by the window that asked, so the row can be drawn before this call returns. A
    /// chat created without one gets an id here.
    pub id: Option<String>,
    pub project_id: Option<String>,
    pub agent: AgentKind,
    pub model: Option<String>,
    pub access_mode: AccessMode,
    pub effort: Option<String>,
    /// None follows Settings → Tokens.
    #[serde(default)]
    pub compact_window: Option<u64>,
}

impl NewChat {
    /// These options on the agent, model and effort of `pick`. What the pick leaves open stays,
    /// except on another agent or model: there the model is the agent's for new chats, and the
    /// effort is the agent's own.
    #[must_use]
    pub fn picked(mut self, pick: &AgentPick, settings: &Settings) -> Self {
        if pick.agent != self.agent || pick.model.is_some() {
            self.effort = None;
        }
        if pick.agent != self.agent {
            self.agent = pick.agent;
            self.model = settings.tokens.default_models.get(&pick.agent).cloned();
        }
        if pick.model.is_some() {
            self.model.clone_from(&pick.model);
        }
        if pick.effort.is_some() {
            self.effort.clone_from(&pick.effort);
        }
        self
    }
}

/// Notes a change to the chat `id` in its log.
pub(super) fn note(id: &str, text: String) {
    CHAT_LOG.text(LogLevel::Info, id, "chat", text);
}

/// The `app_state` key of where a chat's next Claude turn picks its session up.
fn resume_point_key(chat_id: &str) -> String {
    format!("claude-resume-point:{chat_id}")
}

impl Core {
    /// Makes a new chat and stores it.
    ///
    /// # Errors
    ///
    /// Returns an error when the project is unknown or the chat cannot be saved.
    pub(crate) fn create_chat(&self, new: NewChat) -> Result<Chat, Error> {
        let NewChat {
            id,
            project_id,
            agent,
            model,
            access_mode,
            effort,
            compact_window,
        } = new;
        if let Some(id) = &project_id {
            self.project_root(id)?;
        }
        let title = if project_id.is_some() {
            "New task"
        } else {
            "New chat"
        };
        let created_at = now_ms();
        let mut chat = Chat {
            id: id.unwrap_or_else(new_id),
            project_id,
            model,
            effort,
            compact_window,
            created_at,
            position: -(created_at as i64),
            ..Chat::new(title.into(), agent, access_mode)
        };
        self.give_project_granular(&mut chat);
        self.store.insert_chats(vec![chat.clone()])?;
        self.give_default_account(&chat.id)?;
        note(
            &chat.id,
            format!(
                "created: {:?}, model {}, {:?} access, effort {}, {}",
                chat.agent,
                chat.model.as_deref().unwrap_or("default"),
                chat.access_mode,
                chat.effort.as_deref().unwrap_or("default"),
                if chat.project_id.is_some() {
                    "in a project"
                } else {
                    "a chat"
                },
            ),
        );
        Ok(chat)
    }

    pub(crate) fn relocate_chat(
        &self,
        id: &str,
        project_id: Option<&str>,
        folder_id: Option<&str>,
    ) -> Result<Chat, Error> {
        let chat = self.chat(id)?;
        if !chat.messages.is_empty() || chat.parent.is_some() {
            return Err("Only an empty chat can move to another project".into());
        }
        let folder_id = project_id.and(folder_id);
        if let Some(pid) = project_id {
            self.project_root(pid)?;
        }
        if let Some(fid) = folder_id {
            let folder = self.folder(fid)?;
            if Some(folder.project_id.as_str()) != project_id {
                return Err("Folder does not belong to that project".into());
            }
        }
        let apply_granular = project_id != chat.project_id.as_deref() && project_id.is_some();
        let granular = apply_granular.then(|| {
            let mut probe = chat.clone();
            probe.project_id = project_id.map(str::to_owned);
            self.give_project_granular(&mut probe);
            (probe.agent, probe.model, probe.effort)
        });
        self.store.update_chat(id, |t| {
            t.project_id = project_id.map(str::to_owned);
            t.folder_id = folder_id.map(str::to_owned);
            if t.title == "New chat" || t.title == "New task" {
                t.title = if project_id.is_some() {
                    "New task".into()
                } else {
                    "New chat".into()
                };
            }
            if let Some((agent, model, effort)) = granular {
                t.agent = agent;
                t.model = model;
                t.effort = effort;
            }
        })?;
        if let Some(fid) = folder_id {
            let ids: Vec<String> = std::iter::once(id.to_owned())
                .chain(self.store.with_chats(|chats| {
                    chats
                        .iter()
                        .filter(|t| {
                            t.id != id
                                && t.project_id.as_deref() == project_id
                                && t.folder_id.as_deref() == Some(fid)
                                && t.archived_at.is_none()
                        })
                        .map(|t| t.id.clone())
                        .collect::<Vec<_>>()
                }))
                .collect();
            self.store.reorder_chats(&ids, Some(fid))?;
        }
        self.chat(id)
    }

    /// Starts a new chat with the conversation of `chat_id` up to and including `message_id`,
    /// and the same agent and settings, in a session of its own so the original chat goes on
    /// unchanged. Claude branches its session at that reply, so the fork keeps every call and
    /// result and reads them from the cache; other agents, and replies without a cursor, are
    /// given the conversation as a transcript on the fork's first turn.
    ///
    /// A fork of a task in a worktree works in that worktree too, or with `new_worktree`, in one
    /// of its own made from it with what it hadn't committed. None follows the project's setting.
    /// Making a worktree runs git, so this belongs off the UI thread.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat or the message is not found, or the fork cannot be saved.
    pub fn fork_chat(
        &self,
        chat_id: &str,
        message_id: &str,
        new_worktree: Option<bool>,
    ) -> Result<Chat, Error> {
        let source = self.chat(chat_id)?;
        // A subagent works in the worktree of the task that started it.
        let worktree_of = source
            .parent
            .as_ref()
            .map_or(chat_id, |p| p.chat_id.as_str())
            .to_owned();
        let end = source
            .messages
            .iter()
            .position(|m| m.id == message_id)
            .ok_or("Message not found")?;
        let created_at = now_ms();
        let branch = match (&source.session_id, &source.messages[end].cursor) {
            // A shared chat's replies are from several sessions, so its fork is sent a transcript.
            (Some(session), Some(at))
                if source.agent == AgentKind::Claude && self.room(chat_id).is_none() =>
            {
                Some((
                    session.clone(),
                    ResumePoint {
                        at: at.clone(),
                        fork: true,
                    },
                ))
            }
            _ => None,
        };
        // Message ids are unique across chats, so the copies get new ones.
        let messages = source.messages[..=end]
            .iter()
            .map(|m| {
                Arc::new(Message {
                    id: new_id(),
                    queued: false,
                    background: Vec::new(),
                    // The original chat's checkpoints stay with it, and its cursors name messages
                    // of its own session.
                    turn: None,
                    cursor: None,
                    via: None,
                    ..Message::clone(m)
                })
            })
            .collect();
        let chat = Chat {
            id: new_id(),
            title: format!("{} (fork)", source.title),
            // The first turn branches the original's session, and takes the new one it gets.
            session_id: branch.as_ref().map(|(session, _)| session.clone()),
            created_at,
            messages,
            goal: None,
            position: -(created_at as i64),
            archived_at: None,
            parent: None,
            imported_from: None,
            context_pending: true,
            role_pending: false,
            favorite: false,
            pinned: false,
            unread: false,
            ..source
        };
        self.store.insert_chats(vec![chat.clone()])?;
        self.inherit_account(chat_id, &chat.id)?;
        if let Some((_, point)) = &branch {
            self.set_resume_point(&chat.id, Some(point))?;
        }
        self.give_fork_worktree(
            &worktree_of,
            &chat.id,
            chat.project_id.as_deref(),
            new_worktree,
        )?;
        note(
            &chat.id,
            format!("forked from {chat_id} at message {message_id}"),
        );
        Ok(chat)
    }

    /// Where the chat's next Claude turn picks its session up, when an undo or a fork set it.
    pub(crate) fn resume_point(&self, chat_id: &str) -> Option<ResumePoint> {
        let json = self.store.state(&resume_point_key(chat_id))?;
        serde_json::from_str(&json).ok()
    }

    /// Sets where the chat's next Claude turn picks its session up, or forgets it for None.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub(crate) fn set_resume_point(
        &self,
        chat_id: &str,
        point: Option<&ResumePoint>,
    ) -> Result<(), Error> {
        let key = resume_point_key(chat_id);
        match point {
            Some(point) => {
                let json = serde_json::to_string(point).map_err(|e| e.to_string())?;
                self.store.set_state(&key, &json)
            }
            None => self.store.clear_state(&key),
        }
    }

    /// Ends what a chat that is about to be deleted has outside the database: its agent and
    /// jobs, the snapshots its turns left in the project's repository, and its API session.
    pub(crate) fn forget_chat(&self, id: &str) {
        self.runner.cancel(id);
        self.runner.forget_jobs(id);
        self.remove_checkpoints(id);
        self.remove_chat_worktree(id);
        self.remove_api_session(id);
        self.forget_account(id);
        self.forget_room(id);
        crate::core::logging::CHAT_LOG.forget(id);
    }

    /// Permanently deletes a chat and its messages.
    pub(crate) fn delete_chat(&self, id: &str) {
        // Its subagents' chats go with it, and stop first: they work in its worktree, which
        // goes with it.
        let children: Vec<_> = self
            .store
            .chats()
            .into_iter()
            .filter(|t| t.parent.as_ref().is_some_and(|p| p.chat_id == id))
            .collect();
        for child in &children {
            self.forget_chat(&child.id);
        }
        self.forget_chat(id);
        if self.store.chat(id).is_some_and(|t| t.project_id.is_none()) {
            let _ = std::fs::remove_dir_all(self.chat_dir(id));
        }
        // What its replies cost still counts in Settings → Costs.
        self.keep_reply_costs(id, 0);
        for child in &children {
            self.keep_reply_costs(&child.id, 0);
        }
        if let Err(e) = self.store.delete_chat(id) {
            log::warn!(error:% = e; "failed to delete chat: {{error}}");
        }
        for child in &children {
            if let Err(e) = self.store.delete_chat(&child.id) {
                log::warn!(error:% = e; "failed to delete a subagent's chat: {{error}}");
            }
        }
    }

    /// Clears a chat: any running turn is cancelled, then its messages and agent session are
    /// deleted. The chat stays in the sidebar, empty.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat's messages and session cannot be deleted from the database.
    pub fn clear_chat(&self, chat_id: &str) -> Result<(), Error> {
        // The agent process goes too, since it holds the session being deleted.
        self.stop_turn(chat_id, false);
        self.remove_checkpoints(chat_id);
        self.remove_api_session(chat_id);
        self.keep_reply_costs(chat_id, 0);
        self.store.clear_chat(chat_id)?;
        note(
            chat_id,
            "cleared: its messages and agent session were deleted".into(),
        );
        Ok(())
    }

    /// Deletes the saved conversation of an API task, which Patchwork keeps itself, and the tool
    /// output saved beside it.
    fn remove_api_session(&self, chat_id: &str) {
        let Some(chat) = self.store.chat(chat_id) else {
            return;
        };
        if let (AgentKind::Api, Some(session)) = (chat.agent, &chat.session_id) {
            let dir = crate::core::provider::api::sessions_dir();
            let _ = std::fs::remove_file(dir.join(format!("{session}.json")));
            if crate::core::system::files::paths::is_plain_file_name(session) {
                let _ = std::fs::remove_dir_all(dir.join(session));
            }
        }
    }
}
