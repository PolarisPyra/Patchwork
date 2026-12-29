use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use patchwork_protocol::Capabilities;
use patchwork_protocol::frames::{Answer, ErrorMessage, Failure};
use serde_json::Value;

use super::{Live, MAX_IN_FLIGHT};
use crate::server::rpc::{self, Caller};

pub(super) struct InFlight(pub(super) Arc<AtomicUsize>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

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

pub(super) fn answer_text(
    live: &Live,
    caller: &Caller,
    peer_caps: Option<Capabilities>,
    text: &str,
) -> String {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return frame_text(&failure(Value::Null, "Not JSON"));
    };
    answer_frame(live, caller, peer_caps, &frame)
}

pub(super) fn try_acquire_slot(in_flight: &AtomicUsize) -> bool {
    let mut current = in_flight.load(Ordering::SeqCst);
    while current < MAX_IN_FLIGHT {
        match in_flight.compare_exchange_weak(
            current,
            current + 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            Ok(_) => return true,
            Err(observed) => current = observed,
        }
    }
    false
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
