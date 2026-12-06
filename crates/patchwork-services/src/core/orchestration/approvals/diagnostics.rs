use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::core::system::Locked;

const REQUEST_TTL: Duration = Duration::from_secs(7200);
const MAX_TRACKED_REQUESTS: usize = 512;

static WRITE_FAILURES: AtomicU64 = AtomicU64::new(0);
static DOUBLE_RESOLVES: AtomicU64 = AtomicU64::new(0);
static LAPSED_STOP: AtomicU64 = AtomicU64::new(0);
static LAPSED_CRASH: AtomicU64 = AtomicU64::new(0);
static LAPSED_WITHDRAWN: AtomicU64 = AtomicU64::new(0);
static LAPSED_IDLE: AtomicU64 = AtomicU64::new(0);
static RESOLVED_COUNT: AtomicU64 = AtomicU64::new(0);
static TOTAL_LATENCY_MS: AtomicU64 = AtomicU64::new(0);
static UNMAPPED_METHODS: AtomicU64 = AtomicU64::new(0);
static UNGUARDED_BLOCKS: AtomicU64 = AtomicU64::new(0);
static REQUESTED_AT: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn note_write_failure() {
    WRITE_FAILURES.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_double_resolve() {
    DOUBLE_RESOLVES.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_lapsed_stop() {
    LAPSED_STOP.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_lapsed_crash() {
    LAPSED_CRASH.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_lapsed_withdrawn() {
    LAPSED_WITHDRAWN.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_lapsed_idle() {
    LAPSED_IDLE.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn note_unmapped_method(provider: &str, method: &str) {
    UNMAPPED_METHODS.fetch_add(1, Ordering::Relaxed);
    log::warn!(provider, method; "unmapped provider request method");
}

pub(crate) fn note_unguarded_block(agent: &str) {
    UNGUARDED_BLOCKS.fetch_add(1, Ordering::Relaxed);
    log::warn!(agent; "blocked unguarded turn");
}

pub(crate) fn note_requested(approval_id: &str, chat_id: &str, source: &str) {
    let now = Instant::now();
    let mut map = REQUESTED_AT.locked();
    map.retain(|_, at| now.saturating_duration_since(*at) < REQUEST_TTL);
    if map.len() >= MAX_TRACKED_REQUESTS
        && let Some(oldest) = map
            .iter()
            .min_by_key(|(_, at)| **at)
            .map(|(k, _)| k.clone())
    {
        map.remove(&oldest);
    }
    map.insert(approval_id.to_owned(), now);
    log::info!(
        stage = "requested",
        approval_id,
        chat = chat_id,
        decision_source = source;
        "approval lifecycle"
    );
}

pub(crate) fn note_decision(
    approval_id: &str,
    chat_id: &str,
    decision_source: &str,
    allowed: bool,
) {
    log::info!(
        stage = "decided",
        approval_id,
        chat = chat_id,
        decision_source,
        allowed;
        "approval lifecycle"
    );
}

pub(crate) fn note_delivered(approval_id: &str, chat_id: &str, allowed: bool, auto: bool) {
    let latency_ms = REQUESTED_AT.locked().remove(approval_id).map_or(0, |at| {
        u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX)
    });
    RESOLVED_COUNT.fetch_add(1, Ordering::Relaxed);
    TOTAL_LATENCY_MS.fetch_add(latency_ms, Ordering::Relaxed);
    log::info!(
        stage = "resolved",
        approval_id,
        chat = chat_id,
        allowed,
        auto,
        latency_ms;
        "approval lifecycle"
    );
}

#[must_use]
pub(crate) fn snapshot() -> Value {
    let resolved = RESOLVED_COUNT.load(Ordering::Relaxed);
    let total_ms = TOTAL_LATENCY_MS.load(Ordering::Relaxed);
    let avg_latency_ms = total_ms.checked_div(resolved).unwrap_or(0);
    let relay = crate::core::ipc::relay_diagnostics();
    json!({
        "write_failures": WRITE_FAILURES.load(Ordering::Relaxed),
        "double_resolves": DOUBLE_RESOLVES.load(Ordering::Relaxed),
        "lapsed_stop": LAPSED_STOP.load(Ordering::Relaxed),
        "lapsed_crash": LAPSED_CRASH.load(Ordering::Relaxed),
        "lapsed_withdrawn": LAPSED_WITHDRAWN.load(Ordering::Relaxed),
        "lapsed_idle": LAPSED_IDLE.load(Ordering::Relaxed),
        "resolved_count": resolved,
        "avg_latency_ms": avg_latency_ms,
        "unmapped_methods": UNMAPPED_METHODS.load(Ordering::Relaxed),
        "unguarded_blocks": UNGUARDED_BLOCKS.load(Ordering::Relaxed),
        "relay_dropped_clients": relay.dropped_clients,
        "hook_unmapped_tools": relay.unmapped_tools,
        "hook_parse_failures": relay.hook_parse_failures,
    })
}
