//! What is written in each chat's composer and not yet sent, which the window and paired phones
//! share: its text, and the chats the text brings in.

use std::collections::HashMap;

use patchwork_domain::chats::Attachment;
use patchwork_domain::handoff::ChatMention;

use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::{Core, Error};

const DRAFTS_KEY: &str = "chat_drafts_text";
const MENTIONS_KEY: &str = "chat_drafts_chats";
const ATTACHMENTS_KEY: &str = "chat_drafts_attachments";

fn read<T: serde::de::DeserializeOwned + Default>(raw: Option<String>) -> T {
    raw.and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

impl Core {
    /// Each chat's unsent composer text, by chat id.
    #[must_use]
    pub fn chat_drafts(&self) -> HashMap<String, String> {
        read(self.store.state(DRAFTS_KEY))
    }

    /// Chat `chat_id`'s unsent composer text, if it has any.
    #[must_use]
    pub fn chat_draft(&self, chat_id: &str) -> Option<String> {
        self.chat_drafts().remove(chat_id)
    }

    /// The chats each chat's unsent composer text brings in, by chat id.
    #[must_use]
    pub fn chat_draft_mentions_all(&self) -> HashMap<String, Vec<ChatMention>> {
        read(self.store.state(MENTIONS_KEY))
    }

    /// The chats chat `chat_id`'s unsent composer text brings in.
    #[must_use]
    pub fn chat_draft_mentions(&self, chat_id: &str) -> Vec<ChatMention> {
        self.chat_draft_mentions_all()
            .remove(chat_id)
            .unwrap_or_default()
    }

    /// The attachments kept on each chat's unsent composer draft, by chat id.
    #[must_use]
    pub fn chat_draft_attachments_all(&self) -> HashMap<String, Vec<Attachment>> {
        read(self.store.state(ATTACHMENTS_KEY))
    }

    /// Saves `attachments` for chat `chat_id`'s unsent composer draft.
    ///
    /// # Errors
    ///
    /// Returns an error when the attachments cannot be saved.
    pub fn set_chat_draft_attachments(
        &self,
        chat_id: &str,
        attachments: &[Attachment],
    ) -> Result<(), Error> {
        self.store.update_state(ATTACHMENTS_KEY, |raw| {
            let mut all: HashMap<String, Vec<Attachment>> = read(raw);
            let before = if attachments.is_empty() {
                all.remove(chat_id)
            } else {
                all.insert(chat_id.to_owned(), attachments.to_vec())
            };
            let changed = before.as_deref().unwrap_or_default() != attachments;
            changed.then(|| serde_json::to_string(&all).unwrap_or_default())
        })
    }

    /// Keeps `text` as chat `chat_id`'s unsent composer text, with the chats it brings in.
    ///
    /// Blank text forgets both. The caller passes only the chats the text still names. A change
    /// is announced as [`ChatEvent::DraftChanged`]. Returns whether the text or its chats
    /// changed.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the drafts cannot be saved.
    pub fn set_chat_draft(
        &self,
        chat_id: &str,
        text: &str,
        mentions: &[ChatMention],
    ) -> Result<bool, Error> {
        if self.store.with_chat_as_held(chat_id, |_| ()).is_none() {
            return Err(format!("No chat {chat_id}").into());
        }
        let kept = (!text.trim().is_empty()).then_some(text);
        let mentions = if kept.is_some() { mentions } else { &[] };
        let mut text_changed = false;
        self.store.update_state(DRAFTS_KEY, |raw| {
            let mut drafts: HashMap<String, String> = read(raw);
            let before = match kept {
                Some(text) => drafts.insert(chat_id.to_owned(), text.to_owned()),
                None => drafts.remove(chat_id),
            };
            text_changed = before.as_deref() != kept;
            text_changed.then(|| serde_json::to_string(&drafts).unwrap_or_default())
        })?;
        let mut mentions_changed = false;
        self.store.update_state(MENTIONS_KEY, |raw| {
            let mut all: HashMap<String, Vec<ChatMention>> = read(raw);
            let before = if mentions.is_empty() {
                all.remove(chat_id)
            } else {
                all.insert(chat_id.to_owned(), mentions.to_vec())
            };
            mentions_changed = before.as_deref().unwrap_or_default() != mentions;
            mentions_changed.then(|| serde_json::to_string(&all).unwrap_or_default())
        })?;
        let changed = text_changed || mentions_changed;
        if changed {
            self.emit(ChatEventEnvelope {
                chat_id: chat_id.to_owned(),
                event: ChatEvent::DraftChanged {
                    text: kept.unwrap_or_default().to_owned(),
                    mentions: mentions.to_vec(),
                },
            });
        }
        Ok(changed)
    }
}
