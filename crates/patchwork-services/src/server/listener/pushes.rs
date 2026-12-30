use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use crate::platform::Locked;
use patchwork_protocol::chats::Chat;
use patchwork_protocol::messages::{Message as ChatMessage, MessageStatus};
use patchwork_protocol::pushes::{MessageAppended, Push};
use tungstenite::Utf8Bytes;

use super::{GATHER, Live, REMEMBERED, SETTLE, Shared};
use crate::server::rpc::Touched;

/// What the pusher last sent, which is what tells it how little to send next.
#[derive(Default)]
struct Sent {
    /// Each chat as it was last pushed.
    chats: HashMap<String, Chat>,
    /// Each streaming message as it was last pushed, by its id.
    streaming: HashMap<String, ChatMessage>,
}

impl Sent {
    /// Sends `push` to the sockets, unless they have it: a chat or a streaming message pushed
    /// again as it was is not sent, and a streaming message that only gained text is sent as
    /// that text to the sockets that take it.
    fn push(&mut self, shared: &Shared, push: &Push) {
        match push {
            Push::ChatUpserted(chat) => {
                if self.chats.get(&chat.id) == Some(chat) {
                    return;
                }
                self.chats.insert(chat.id.clone(), chat.clone());
                shared.broadcast(push, None);
            }
            Push::MessageUpserted(message) => {
                let before = self.streaming.get(&message.id);
                if before == Some(message) {
                    return;
                }
                let gained = before
                    .and_then(|before| MessageAppended::between(before, message))
                    .map(Push::MessageAppended);
                shared.broadcast(push, gained.as_ref());
                if message.status == MessageStatus::Streaming {
                    if self.streaming.len() >= REMEMBERED {
                        self.streaming.clear();
                    }
                    self.streaming.insert(message.id.clone(), message.clone());
                } else {
                    self.streaming.remove(&message.id);
                }
            }
            Push::MessageDeleted(gone) => {
                self.streaming.remove(&gone.id);
                shared.broadcast(push, None);
            }
            Push::ChatDeleted(gone) => {
                self.chats.remove(&gone.id);
                self.streaming
                    .retain(|_, message| message.chat_id != gone.id);
                shared.broadcast(push, None);
            }
            Push::MessageAppended(_)
            | Push::UpdateChanged(_)
            | Push::ProjectsChanged
            | Push::SettingsChanged(_) => shared.broadcast(push, None),
        }
    }
}

/// Turns changes into pushes, gathering each burst into one round.
///
/// A change after a quiet spell goes out at once; while changes keep coming, as a streaming
/// reply's do, a round goes out every [`GATHER`].
pub(super) fn push_changes(live: &Live, changes: &Receiver<Touched>) {
    let mut sent = Sent::default();
    let mut last_round: Option<Instant> = None;
    while let Ok(first) = changes.recv() {
        let now = Instant::now();
        let settled = now + SETTLE;
        let deadline = last_round.map_or(settled, |last| settled.max(last + GATHER));
        let mut gathered: Vec<Touched> = vec![first];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match changes.recv_timeout(left) {
                Ok(touched) => gathered.push(touched),
                Err(_) => break,
            }
        }
        let Some(backend) = live.backend.upgrade() else {
            return;
        };
        // A client that connects is brought up to date by what it loads, whatever was sent to
        // those before it; with no one connected there is no one to have what was sent.
        if live.shared.sockets.locked().is_empty() {
            sent = Sent::default();
            last_round = None;
            continue;
        }
        let mut by_chat: Vec<Touched> = Vec::new();
        for touched in gathered {
            match by_chat.iter_mut().find(|t| t.chat_id == touched.chat_id) {
                Some(seen) => seen.merge(touched),
                None => by_chat.push(touched),
            }
        }
        for touched in &by_chat {
            for push in super::super::events::client_pushes(&backend, touched) {
                sent.push(&live.shared, &push);
            }
        }
        last_round = Some(Instant::now());
    }
}

pub(super) fn downgrade_expired(push: &Push) -> Push {
    let Push::MessageUpserted(message) = push else {
        return push.clone();
    };
    let mut message = message.clone();
    for part in &mut message.parts {
        if let patchwork_protocol::messages::Part::Approval { state, .. } = part
            && *state == patchwork_protocol::messages::ApprovalState::Expired
        {
            *state = patchwork_protocol::messages::ApprovalState::Denied;
        }
    }
    Push::MessageUpserted(message)
}

/// Serializes `push`'s data payload once so it can be wrapped in per-socket frames without
/// re-encoding JSON for each connected client.
pub(super) fn push_data(push: &Push) -> String {
    // Pushes are maps of strings and numbers, which always serialize.
    push.data_json().unwrap_or_else(|_| "null".into())
}

/// Wraps a pre-serialized push payload `data` with its push `name` and sequence number `seq`, in
/// the order [`patchwork_protocol::frames::PushFrame`] has them.
pub(super) fn push_frame_with_data(name: &str, data: &str, seq: u64) -> Utf8Bytes {
    Utf8Bytes::from(format!(r#"{{"push":"{name}","data":{data},"seq":{seq}}}"#))
}
