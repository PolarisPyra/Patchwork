//! What is written in each chat's composer and not yet sent, which the window and paired phones
//! share.

use std::collections::HashMap;

use crate::core::events::{ChatEvent, ChatEventEnvelope};
use crate::core::{Core, Error};

const DRAFTS_KEY: &str = "chat_drafts_text";

fn read(raw: Option<String>) -> HashMap<String, String> {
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

    /// Keeps `text` as chat `chat_id`'s unsent composer text; blank text forgets it.
    ///
    /// A change is announced as [`ChatEvent::DraftChanged`]. Returns whether the text changed.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the drafts cannot be saved.
    pub fn set_chat_draft(&self, chat_id: &str, text: &str) -> Result<bool, Error> {
        if self.store.chat(chat_id).is_none() {
            return Err(format!("No chat {chat_id}").into());
        }
        let kept = (!text.trim().is_empty()).then_some(text);
        let mut changed = false;
        self.store.update_state(DRAFTS_KEY, |raw| {
            let mut drafts = read(raw);
            let before = match kept {
                Some(text) => drafts.insert(chat_id.to_owned(), text.to_owned()),
                None => drafts.remove(chat_id),
            };
            changed = before.as_deref() != kept;
            changed.then(|| serde_json::to_string(&drafts).unwrap_or_default())
        })?;
        if changed {
            self.emit(ChatEventEnvelope {
                chat_id: chat_id.to_owned(),
                event: ChatEvent::DraftChanged {
                    text: kept.unwrap_or_default().to_owned(),
                },
            });
        }
        Ok(changed)
    }
}
