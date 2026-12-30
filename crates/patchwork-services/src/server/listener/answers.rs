use patchwork_protocol::Capabilities;
use patchwork_protocol::frames::{Answer, ErrorMessage, Failure};
use serde_json::Value;

use super::Live;
use crate::server::rpc::{self, Caller};

pub(super) fn is_concurrent_read(method: &str) -> bool {
    matches!(
        method,
        "messages.list"
            | "messages.attachment"
            | "chats.list"
            | "chats.handoff"
            | "chats.keptHandoff"
            | "projects.list"
            | "approvals.list"
            | "usage.list"
            | "models.list"
            | "update.status"
            | "auth.devices"
            | "agents.list"
            | "settings.get"
            | "server.info"
            | "pairing.info"
            | "events.since"
    )
}

/// Interactive visible-chat and core sync reads that jump ahead of speculative or heavy background
/// reads when a socket's read pool is saturated.
pub(super) fn is_priority_read(method: &str) -> bool {
    matches!(
        method,
        "messages.list"
            | "approvals.list"
            | "chats.list"
            | "projects.list"
            | "server.info"
            | "events.since"
    )
}

/// The answer to one frame from a socket.
pub(super) fn answer_frame(
    live: &Live,
    caller: &Caller,
    peer_caps: Option<Capabilities>,
    frame: &Value,
) -> String {
    let id = frame.get("id").cloned().unwrap_or(Value::Null);
    let failed = |message: &str| frame_text(&failure(id.clone(), message));
    let Some(backend) = live.backend.upgrade() else {
        return failed("Patchwork is closing");
    };
    // A device's rights are read anew, so one revoked or narrowed since it connected cannot go
    // on as it was.
    let caller = match caller {
        Caller::Server => Caller::Server,
        Caller::Device { id, .. } => match backend.store().paired_device(id) {
            Ok(Some(paired)) => Caller::Device {
                id: paired.device.id,
                scopes: paired.device.scopes,
            },
            _ => return failed("Unauthorized"),
        },
    };
    let method = frame["method"].as_str().unwrap_or_default();
    match rpc::dispatch(
        live,
        &backend,
        Some(&caller),
        peer_caps,
        method,
        &params_of(frame),
    ) {
        Ok(result) => frame_text(&Answer { id, result }),
        Err(e) => failed(&e.to_string()),
    }
}

/// A frame's params; an empty object when it has none.
pub(super) fn params_of(frame: &Value) -> Value {
    match frame.get("params") {
        None | Some(Value::Null) => Value::Object(serde_json::Map::new()),
        Some(params) => params.clone(),
    }
}

/// A failed request's frame.
pub(super) fn failure(id: Value, message: &str) -> Failure {
    Failure {
        id,
        error: ErrorMessage::new(message),
    }
}

/// A frame as the text sent on a socket.
pub(super) fn frame_text<T: serde::Serialize>(frame: &T) -> String {
    // Frames are maps of strings and JSON values, which always serialize.
    serde_json::to_string(frame).unwrap_or_default()
}
