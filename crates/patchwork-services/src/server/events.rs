//! What the server pushes to open sockets when a chat changes.

use std::sync::Arc;

use patchwork_protocol::pushes::{ChatGone, MessageGone, Push};

use super::Touched;
use super::wire::{client_chat_as, client_message, with_draft};
use crate::core::Core;
use crate::core::chats::Message;
use crate::core::events::ChatEvent;

fn collect_touched(messages: &[Arc<Message>], ids: &[String]) -> Vec<Arc<Message>> {
    if ids.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::with_capacity(ids.len());
    for message in messages.iter().rev() {
        if ids.iter().any(|id| id == &message.id) {
            found.push(Arc::clone(message));
            if found.len() == ids.len() {
                break;
            }
        }
    }
    found.reverse();
    found
}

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
    let inspect = |chat: &crate::core::chats::Chat| {
        if let Some(parent) = &chat.parent {
            if !touched.approval_changed {
                return None;
            }
            let changed = collect_touched(&chat.messages, &touched.messages);
            return Some((None, Some(parent.chat_id.clone()), changed));
        }
        let changed = collect_touched(&chat.messages, &touched.messages);
        Some((Some(client_chat_as(chat, running)), None, changed))
    };
    let found = if touched.messages.is_empty() {
        core.store().with_chat_as_held(&touched.chat_id, inspect)
    } else {
        core.store().with_chat(&touched.chat_id, inspect)
    };
    let Some(listed) = found else {
        return deleted();
    };
    let Some((chat, parent_id, changed)) = listed else {
        return Vec::new();
    };
    if let Some(parent_id) = parent_id {
        let mut pushes = Vec::with_capacity(1 + changed.len());
        let parent_running = core.turn_live(&parent_id);
        if let Some(parent) = core
            .store()
            .with_chat_as_held(&parent_id, |c| client_chat_as(c, parent_running))
        {
            pushes.push(Push::ChatUpserted(with_draft(core, parent)));
        }
        pushes.extend(
            changed
                .iter()
                .map(|m| Push::MessageUpserted(client_message(&touched.chat_id, m))),
        );
        return pushes;
    }
    let Some(chat) = chat else {
        return Vec::new();
    };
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
    pushes.insert(0, Push::ChatUpserted(with_draft(core, chat)));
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
        ChatEvent::ApprovalRequested { .. }
        | ChatEvent::ApprovalResolved { .. }
        | ChatEvent::SecretResolved { .. }
        | ChatEvent::TurnCompleted { .. } => {
            touched.approval_changed = true;
            touched
                .messages
                .extend(event.client_message_id().map(String::from));
        }
        _ => touched
            .messages
            .extend(event.client_message_id().map(String::from)),
    }
    touched
}
