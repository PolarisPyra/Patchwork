//! What the server pushes to open sockets when a chat changes.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;

use patchwork_protocol::pushes::{ChatGone, MessageGone, Push};

use super::Touched;
use super::wire::{client_chat_as, client_message, run_of};
use crate::core::Core;
use crate::core::events::ChatEvent;

/// The pushes that bring a client up to date after the change `touched` describes.
pub(super) fn client_pushes(core: &Core, touched: &Touched) -> Vec<Push> {
    let deleted = || {
        vec![Push::ChatDeleted(ChatGone {
            id: touched.chat_id.clone(),
        })]
    };
    if touched.deleted {
        return deleted();
    }
    let running = core.turn_live(&touched.chat_id);
    let found = core.store().with_chat(&touched.chat_id, |chat| {
        // A subagent's chat is not listed, so its changes are not news to a client.
        if chat.parent.is_some() {
            return None;
        }
        let changed: Vec<_> = chat
            .messages
            .iter()
            .filter(|m| touched.messages.contains(&m.id))
            .map(Arc::clone)
            .collect();
        Some((
            client_chat_as(chat, running),
            chat.agent_id.clone(),
            changed,
        ))
    });
    let Some(listed) = found else {
        return deleted();
    };
    let Some((mut chat, agent_id, changed)) = listed else {
        return Vec::new();
    };
    let agent = agent_id.and_then(|id| core.agent(&id));
    run_of(&mut chat, agent.as_ref());
    let mut pushes = Vec::with_capacity(1 + changed.len() + touched.removed.len());
    pushes.extend(
        changed
            .iter()
            .map(|m| Push::MessageUpserted(client_message(&chat.id, m))),
    );
    pushes.extend(touched.removed.iter().map(|id| {
        Push::MessageDeleted(MessageGone {
            chat_id: chat.id.clone(),
            id: id.clone(),
        })
    }));
    pushes.insert(0, Push::ChatUpserted(chat));
    pushes
}

/// What a chat event changed, for the pushes.
pub(super) fn touched_by(chat_id: &str, event: &ChatEvent) -> Touched {
    let mut touched = Touched {
        chat_id: chat_id.to_string(),
        ..Touched::default()
    };
    match event {
        ChatEvent::MessageRemoved { message_id } => touched.removed.push(message_id.clone()),
        ChatEvent::ChatDeleted => touched.deleted = true,
        // The rest change a message clients show, or else the chat, which is pushed anew.
        _ => touched
            .messages
            .extend(event.client_message_id().map(String::from)),
    }
    touched
}
