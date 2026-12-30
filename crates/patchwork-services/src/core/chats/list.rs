//! The chat list and a chat's place in it: order, name, archive, favorite and pin.

use std::sync::Arc;
use crate::core::Error;
use crate::core::system::now_ms;
use crate::core::chats::{ApprovalStatus, LastPlace, Chat};
use crate::core::chats::title::clean_name;
use crate::core::Core;

use super::lifecycle::note;

/// `app_state` key for the chat the user had open last.
pub const LAST_CHAT_KEY: &str = "last_chat_id";

/// `app_state` key for what filled the window when the app last closed.
pub const LAST_PLACE_KEY: &str = "last_place";

/// `chat` with only its last message and those still streaming, running background tasks,
/// queued, or waiting on an approval, so listing every chat does not send each one's whole history.
fn chat_summary(chat: &Chat) -> Chat {
    let last = chat.messages.len().saturating_sub(1);
    let messages = chat
        .messages
        .iter()
        .enumerate()
        .filter(|(i, m)| {
            *i == last
                || m.is_streaming()
                || m.background.iter().any(|task| task.status.is_live())
                || m.queued
                || m.approvals
                    .iter()
                    .any(|a| a.status == ApprovalStatus::Pending)
        })
        .map(|(_, m)| Arc::clone(m))
        .collect();
    chat.with_messages(messages)
}

impl Core {
    /// Every chat, each with only the messages the task list reads: the last one, and any
    /// still streaming, running background tasks, queued, or waiting on an approval. `chat` returns one in full.
    ///
    /// Chats a chat app started run in the background and are left out.
    pub fn list_chats(&self) -> Vec<Arc<Chat>> {
        let background = self.background_chats();
        let mut ts = self.store.summaries(chat_summary);
        ts.retain(|t| !background.contains(&t.id));
        ts.sort_by_key(|t| t.position);
        ts
    }

    /// One chat with all its messages.
    ///
    /// # Errors
    ///
    /// Returns an error when no chat has that id.
    pub fn chat(&self, id: &str) -> Result<Chat, Error> {
        Ok(self.store.chat(id).ok_or(super::NOT_FOUND)?)
    }

    /// The chat `id` as it is held in memory, and whether its tool outputs are in it yet.
    ///
    /// Quick enough for the UI thread; [`Self::read_chat_outputs`] fills in the outputs.
    #[must_use]
    pub fn chat_as_held(&self, id: &str) -> Option<(Chat, bool)> {
        self.store.chat_as_held(id)
    }

    /// Whether chat `id` is currently marked unread, without cloning its messages.
    #[must_use]
    pub fn chat_unread(&self, id: &str) -> bool {
        self.store
            .with_chat_as_held(id, |chat| chat.unread)
            .unwrap_or(false)
    }

    /// The `project_id` of chat `id`, without cloning its messages.
    #[must_use]
    pub fn chat_project_id(&self, id: &str) -> Option<Option<String>> {
        self.store
            .with_chat_as_held(id, |chat| chat.project_id.clone())
    }

    /// The background chat `id` has of its own, without cloning its messages.
    #[must_use]
    pub fn chat_background(&self, id: &str) -> Option<crate::core::backgrounds::ChatBackground> {
        self.store
            .with_chat_as_held(id, |chat| chat.background.clone())
            .flatten()
    }

    /// Title and own background for a top-level chat (None for missing or subagent chats),
    /// without cloning its messages.
    #[must_use]
    pub fn chat_background_info(
        &self,
        id: &str,
    ) -> Option<(String, Option<crate::core::backgrounds::ChatBackground>)> {
        self.store
            .with_chat_as_held(id, |chat| {
                chat.parent
                    .is_none()
                    .then(|| (chat.title.clone(), chat.background.clone()))
            })
            .flatten()
    }

    /// Reads the tool outputs of the chat `id` into memory, without holding the store
    /// meanwhile. Slow on a long chat: call it off the UI thread.
    pub fn read_chat_outputs(&self, id: &str) -> Option<Chat> {
        self.store.read_outputs(id)
    }

    /// The whole output the call `tool_id` of the message `message_id` returned, for a call
    /// whose output a chat holds only part of (`ToolCall::output_cut`). Reads the database.
    #[must_use]
    pub fn tool_output(&self, message_id: &str, tool_id: &str) -> Option<String> {
        self.store.tool_output(message_id, tool_id)
    }

    /// Puts `ids` in `folder_id` (None: the top level) in their new order.
    ///
    /// # Errors
    ///
    /// Returns an error when the folder is unknown or the new order cannot be saved.
    pub fn reorder_chats(&self, ids: &[String], folder_id: Option<&str>) -> Result<(), Error> {
        if let Some(folder_id) = folder_id {
            self.folder(folder_id)?;
        }
        let updated = self.store.reorder_chats(ids, folder_id)?;
        for chat_id in updated {
            self.emit(crate::core::events::ChatEventEnvelope {
                chat_id,
                event: crate::core::events::ChatEvent::OptionsChanged,
            });
        }
        Ok(())
    }

    pub fn move_chat(
        &self,
        id: &str,
        project_id: Option<&str>,
        folder_id: Option<&str>,
        before_id: Option<&str>,
    ) -> Result<(), Error> {
        let (movable, current_project_id, current_folder_id) = self
            .store
            .with_chat_as_held(id, |chat| {
                (
                    chat.parent.is_none()
                        && chat.archived_at.is_none()
                        && !chat.pinned
                        && !chat.favorite,
                    chat.project_id.clone(),
                    chat.folder_id.clone(),
                )
            })
            .ok_or(super::NOT_FOUND)?;
        if !movable {
            return Err("this chat cannot be moved from the sidebar".into());
        }
        // A chat whose turn runs may be reordered where it is, never moved out of its list.
        if self.turn_live(id)
            && (current_project_id.as_deref() != project_id
                || current_folder_id.as_deref() != folder_id)
        {
            return Err("a chat with a running turn can only be reordered in its own list".into());
        }
        if let Some(project_id) = project_id {
            self.project_root(project_id)?;
        }
        if let Some(folder_id) = folder_id {
            let folder = self.folder(folder_id)?;
            if Some(folder.project_id.as_str()) != project_id {
                return Err("the folder is not in the destination project".into());
            }
        }
        if current_project_id.as_deref() != project_id && self.has_worktree_record(id) {
            return Err(
                "merge or clear this task's worktree before moving it to another project".into(),
            );
        }
        if let Some(before_id) = before_id {
            let valid = self
                .store
                .with_chat_as_held(before_id, |before| {
                    before_id != id
                        && before.parent.is_none()
                        && before.archived_at.is_none()
                        && !before.pinned
                        && !before.favorite
                        && before.project_id.as_deref() == project_id
                        && before.folder_id.as_deref() == folder_id
                })
                .ok_or(super::NOT_FOUND)?;
            if !valid {
                return Err("the destination chat is not in the target list".into());
            }
        }
        self.store.update_chat_metadata(id, |chat| {
            chat.project_id = project_id.map(str::to_owned);
            chat.folder_id = folder_id.map(str::to_owned);
            chat.pinned = false;
        })?;
        let mut ids: Vec<String> = self
            .list_chats()
            .into_iter()
            .filter(|chat| {
                chat.project_id.as_deref() == project_id
                    && chat.folder_id.as_deref() == folder_id
                    && chat.archived_at.is_none()
                    && chat.parent.is_none()
                    && !chat.pinned
                    && !chat.favorite
                    && chat.id != id
            })
            .map(|chat| chat.id.clone())
            .collect();
        let at = before_id
            .and_then(|before_id| ids.iter().position(|chat_id| chat_id == before_id))
            .unwrap_or(ids.len());
        ids.insert(at, id.to_owned());
        self.reorder_chats(&ids, folder_id)
    }

    /// The chat that was open when the app last closed, if one was recorded.
    pub fn last_chat_id(&self) -> Option<String> {
        self.store.state(LAST_CHAT_KEY)
    }

    /// Remembers `id` as the chat open last, to open it at the next launch.
    ///
    /// # Errors
    ///
    /// Returns an error when the value cannot be saved to the database.
    pub fn set_last_chat_id(&self, id: &str) -> Result<(), Error> {
        self.store.set_state(LAST_CHAT_KEY, id)
    }

    /// What filled the window when the app last closed, if it was recorded and can be read.
    pub fn last_place(&self) -> Option<LastPlace> {
        let saved = self.store.state(LAST_PLACE_KEY)?;
        serde_json::from_str(&saved)
            .inspect_err(|e| log::warn!(error:% = e; "could not read the last place: {{error}}"))
            .ok()
    }

    /// Remembers `place` as what fills the window, to open it at the next launch.
    ///
    /// # Errors
    ///
    /// Returns an error when the value cannot be saved to the database.
    pub fn set_last_place(&self, place: &LastPlace) -> Result<(), Error> {
        let saved = serde_json::to_string(place).map_err(|e| e.to_string())?;
        self.store.set_state(LAST_PLACE_KEY, &saved)
    }

    /// Renames the chat `id`.
    ///
    /// # Errors
    ///
    /// Returns an error when the title is empty, the chat is unknown, or the change cannot be
    /// saved.
    pub(crate) fn rename_chat(&self, id: &str, title: &str) -> Result<(), Error> {
        let title = clean_name(title)?;
        self.store.update_chat_metadata(id, |t| t.title = title)?;
        note(id, "renamed".into());
        Ok(())
    }

    /// Moves a chat to the archive, or back to the task list. A chat that is working cannot be
    /// archived.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown, is currently working, or the change cannot be
    /// saved.
    pub(crate) fn set_chat_archived(&self, id: &str, archived: bool) -> Result<(), Error> {
        if archived {
            let replying = self
                .store
                .with_chats(|chats| {
                    chats
                        .iter()
                        .find(|chat| chat.id == id)
                        .map(|chat| chat.is_replying())
                })
                .ok_or(super::NOT_FOUND)?;
            if self.turn_live(id) || replying {
                return Err("Stop the reply before archiving".into());
            }
            self.runner.retire_idle(id);
            crate::core::logging::CHAT_LOG.forget(id);
            crate::core::agent_tools::end_chat(self, id);
        }
        self.store
            .update_chat_metadata(id, |t| t.archived_at = archived.then(now_ms))?;
        note(id, if archived { "archived" } else { "unarchived" }.into());
        Ok(())
    }

    /// Lists a chat or task under Favorites at the top of the sidebar, or back in its usual spot.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the change cannot be saved.
    pub fn set_chat_favorite(&self, id: &str, favorite: bool) -> Result<(), Error> {
        self.store
            .update_chat_metadata(id, |t| t.favorite = favorite)
    }

    /// Lists a task first in its project, or a chat first among the chats, or back where it was.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the change cannot be saved.
    pub fn set_chat_pinned(&self, id: &str, pinned: bool) -> Result<(), Error> {
        self.store.update_chat_metadata(id, |t| t.pinned = pinned)
    }

    /// Marks a chat as having a reply not yet seen, or as seen.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the change cannot be saved.
    pub fn set_chat_unread(&self, id: &str, unread: bool) -> Result<bool, Error> {
        if self.store.with_chat_as_held(id, |t| t.unread) == Some(unread) {
            return Ok(false);
        }
        self.store.update_chat_metadata(id, |t| t.unread = unread)?;
        Ok(true)
    }
}
