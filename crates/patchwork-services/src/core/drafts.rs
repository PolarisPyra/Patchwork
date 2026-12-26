//! What is written in each chat's composer and not yet sent, which the window and paired phones
//! share: its text, and the chats the text brings in.

use std::collections::HashMap;

use patchwork_domain::chats::Attachment;
use patchwork_domain::handoff::ChatMention;

use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::{Core, Error};

impl Core {
    /// Each chat's unsent composer text, by chat id.
    #[must_use]
    pub fn chat_drafts(&self) -> HashMap<String, String> {
        self.store.chat_drafts()
    }

    /// Chat `chat_id`'s unsent composer text, if it has any.
    #[must_use]
    pub fn chat_draft(&self, chat_id: &str) -> Option<String> {
        self.store.chat_draft(chat_id)
    }

    /// The chats each chat's unsent composer text brings in, by chat id.
    #[must_use]
    pub fn chat_draft_mentions_all(&self) -> HashMap<String, Vec<ChatMention>> {
        self.store.chat_draft_mentions_all()
    }

    /// The chats chat `chat_id`'s unsent composer text brings in.
    #[must_use]
    pub fn chat_draft_mentions(&self, chat_id: &str) -> Vec<ChatMention> {
        self.store.chat_draft_mentions(chat_id)
    }

    /// Chat `chat_id`'s unsent composer text and the chats it brings in.
    #[must_use]
    pub(crate) fn chat_draft_and_mentions(
        &self,
        chat_id: &str,
    ) -> (Option<String>, Vec<ChatMention>) {
        self.store.chat_draft_and_mentions(chat_id)
    }

    /// The attachments kept on each chat's unsent composer draft, by chat id.
    #[must_use]
    pub fn chat_draft_attachments_all(&self) -> HashMap<String, Vec<Attachment>> {
        self.store.chat_draft_attachments_all()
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
        self.store.set_chat_draft_attachments(chat_id, attachments)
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
        let kept = (!text.trim().is_empty()).then_some(text);
        let mentions = if kept.is_some() { mentions } else { &[] };
        let changed = self.store.set_chat_draft(chat_id, kept, mentions)?;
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
