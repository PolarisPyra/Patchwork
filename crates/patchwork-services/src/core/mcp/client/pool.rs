//! The running servers: starting them, their tools, and calling those tools for an API turn.

use crate::core::system::Locked;
use crate::core::Error;
use base64::Engine as _;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::{
    HttpServer, MAX_NAME, MAX_TOOLS, McpServer, POLL, PROTOCOL, PromptInfo, REQUEST_TIMEOUT,
    RETRY_AFTER, ResourceInfo, ResourceTemplateInfo, START_TIMEOUT, StdioServer, ToolInfo,
    TurnTool, read_config, resolved,
};

const COLD_START_WAIT: Duration = Duration::from_millis(2500);

static POOL: OnceLock<Mutex<HashMap<String, Arc<Entry>>>> = OnceLock::new();
static NOTICES: OnceLock<Mutex<HashMap<String, Notices>>> = OnceLock::new();
static LISTENER_IDS: AtomicU64 = AtomicU64::new(1);
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone)]
pub(crate) struct RpcError {
    pub(crate) code: i64,
    pub(crate) message: Error,
}

impl RpcError {
    pub(crate) fn internal(message: impl Into<Error>) -> Self {
        Self {
            code: -32603,
            message: message.into(),
        }
    }
}

pub(crate) fn next_listener_id() -> u64 {
    LISTENER_IDS.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn notices_for(name: &str) -> Notices {
    let mut map = NOTICES.get_or_init(Default::default).locked();
    Arc::clone(map.entry(name.to_string()).or_default())
}

pub(crate) fn pool() -> std::sync::MutexGuard<'static, HashMap<String, Arc<Entry>>> {
    POOL.get_or_init(Default::default).locked()
}

pub fn shutdown() {
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    let entries: Vec<Arc<Entry>> = {
        let mut pool = pool();
        pool.drain().map(|(_, entry)| entry).collect()
    };
    for entry in &entries {
        entry.stop();
    }
    drop(entries);
}

fn new_entry(name: String, config: McpServer) -> Arc<Entry> {
    let notices = notices_for(&name);
    Arc::new(Entry {
        name,
        config,
        state: Mutex::new(ConnState::Idle),
        ready: Condvar::new(),
        notices,
        subscriptions: Mutex::new(HashMap::new()),
    })
}

/// Ensures `name` has a pool entry matching its current config if it is enabled and runs in
/// Patchwork, returning it so callers (such as the MCP relay) can connect on demand.
pub(crate) fn ensure_entry(name: &str) -> Option<Arc<Entry>> {
    if SHUTTING_DOWN.load(Ordering::SeqCst) {
        return None;
    }

    let server = read_config().mcp_servers.remove(name)?;
    if !super::oauth::runs_here(name, &server) {
        return None;
    }
    let config = resolved(name, &server);
    let (entry, stale) = {
        let mut pool = pool();
        if SHUTTING_DOWN.load(Ordering::SeqCst) {
            return None;
        }
        if pool.get(name).is_some_and(|e| e.config == config) {
            (Arc::clone(&pool[name]), None)
        } else {
            let entry = new_entry(name.to_string(), config);
            let old = pool.insert(name.to_string(), Arc::clone(&entry));
            (entry, old)
        }
    };
    if let Some(old) = stale {
        old.stop();
    }
    Some(entry)
}

/// Releases resource subscriptions held by a disconnecting relay session without spawning the
/// server if it is not currently running.
pub(crate) fn release_subscriptions(server: &str, uris: &HashSet<String>) {
    if uris.is_empty() {
        return;
    }
    let Some(entry) = pool().get(server).cloned() else {
        return;
    };
    entry.release_subscriptions(uris);
}

/// The enabled servers, each started if it is not yet, in parallel. A server that failed
/// stays failed until it is changed or restarted, so turns do not wait on it again.
pub(super) fn live_servers() -> Vec<(String, Arc<Conn>)> {
    if SHUTTING_DOWN.load(Ordering::SeqCst) {
        return Vec::new();
    }
    let servers: BTreeMap<String, McpServer> = read_config()
        .mcp_servers
        .into_iter()
        .filter(|(name, s)| super::oauth::runs_here(name, s))
        .map(|(name, s)| {
            let config = resolved(&name, &s);
            (name, config)
        })
        .collect();
    let (entries, evicted) = {
        let mut pool = pool();
        if SHUTTING_DOWN.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let mut evicted = Vec::new();
        pool.retain(|name, entry| {
            let keep = servers.get(name).is_some_and(|s| *s == entry.config);
            if !keep {
                evicted.push(Arc::clone(entry));
            }
            keep
        });
        let entries: Vec<(String, Arc<Entry>)> = servers
            .into_iter()
            .map(|(name, config)| {
                let entry = Arc::clone(
                    pool.entry(name.clone())
                        .or_insert_with(|| new_entry(name.clone(), config)),
                );
                (name, entry)
            })
            .collect();
        (entries, evicted)
    };
    for old in evicted {
        old.stop();
    }
    let handles: Vec<_> = entries
        .into_iter()
        .map(|(name, entry)| std::thread::spawn(move || entry.connect().ok().map(|c| (name, c))))
        .collect();
    handles
        .into_iter()
        .filter_map(|h| h.join().ok().flatten())
        .collect()
}

/// How many MCP tools a turn may offer, after Patchwork's own.
pub fn tool_budget() -> usize {
    MAX_TOOLS.saturating_sub(
        crate::core::harness::tools::definitions()
            .as_array()
            .map_or(0, Vec::len),
    )
}

/// The servers that are up, waiting briefly for cold or starting servers so the first turn
/// after launch does not drop their tools. Any server still starting past `COLD_START_WAIT`
/// finishes in the background for later turns.
fn ready_servers() -> Vec<(String, McpServer, Arc<Conn>)> {
    if SHUTTING_DOWN.load(Ordering::SeqCst) {
        return Vec::new();
    }
    let configured: Vec<(String, McpServer, McpServer)> = read_config()
        .mcp_servers
        .into_iter()
        .filter(|(name, s)| super::oauth::runs_here(name, s))
        .map(|(name, server)| {
            let config = resolved(&name, &server);
            (name, server, config)
        })
        .collect();
    if configured.is_empty() {
        return Vec::new();
    }
    let (entries, evicted) = {
        let mut pool = pool();
        if SHUTTING_DOWN.load(Ordering::SeqCst) {
            return Vec::new();
        }
        let mut evicted = Vec::new();
        let entries: Vec<(String, McpServer, Arc<Entry>)> = configured
            .into_iter()
            .map(|(name, server, config)| {
                let matches = pool.get(&name).is_some_and(|e| e.config == config);
                let entry = if matches {
                    Arc::clone(&pool[&name])
                } else {
                    let entry = new_entry(name.clone(), config);
                    if let Some(old) = pool.insert(name.clone(), Arc::clone(&entry)) {
                        evicted.push(old);
                    }
                    entry
                };
                (name, server, entry)
            })
            .collect();
        (entries, evicted)
    };
    for old in evicted {
        old.stop();
    }
    let mut pending = Vec::new();
    for (_, _, entry) in &entries {
        let needs_start = match &*entry.state.locked() {
            ConnState::Idle => true,
            ConnState::Ready(conn) => !conn.alive(),
            ConnState::Failed(_, at) => at.elapsed() >= RETRY_AFTER,
            ConnState::Starting => false,
        };
        if needs_start {
            let starter = Arc::clone(entry);
            std::thread::spawn(move || {
                let _ = starter.connect();
            });
            pending.push(Arc::clone(entry));
        } else if matches!(&*entry.state.locked(), ConnState::Starting) {
            pending.push(Arc::clone(entry));
        }
    }
    if !pending.is_empty() {
        let deadline = Instant::now() + COLD_START_WAIT;
        for entry in pending {
            entry.wait_ready(deadline);
        }
    }
    let mut out = Vec::new();
    for (name, server, entry) in entries {
        if let ConnState::Ready(conn) = &*entry.state.locked()
            && conn.alive()
        {
            out.push((name, server, Arc::clone(conn)));
        }
    }
    out
}

#[must_use]
pub fn all_turn_tools() -> Vec<TurnTool> {
    let mut taken = HashSet::new();
    let mut out = Vec::new();
    for (server, config, conn) in ready_servers() {
        let tools = conn.tools.locked();
        for tool in tools.iter() {
            if config.disabled_tools.contains(&tool.name) {
                continue;
            }
            let raw = format!("mcp__{}__{}", clean(&server), clean(&tool.name));
            let name = if raw.len() <= MAX_NAME && !taken.contains(&raw) {
                raw
            } else {
                let mut salt = 0u32;
                loop {
                    let candidate = disambiguate_name(&server, &tool.name, salt);
                    if !taken.contains(&candidate) {
                        break candidate;
                    }
                    salt = salt.saturating_add(1);
                }
            };
            taken.insert(name.clone());
            out.push(TurnTool {
                name,
                server: server.clone(),
                tool: tool.name.clone(),
                description: tool.description.clone(),
                parameters: tool.parameters(),
                read_only: tool.read_only,
            });
        }
    }
    out
}

fn disambiguate_name(server: &str, tool: &str, salt: u32) -> String {
    let mut hasher = Sha256::new();
    hasher.update(server.as_bytes());
    hasher.update([0]);
    hasher.update(tool.as_bytes());
    if salt > 0 {
        hasher.update([0]);
        hasher.update(salt.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut suffix = String::with_capacity(9);
    suffix.push('_');
    for byte in &digest[..4] {
        let _ = write!(suffix, "{byte:02x}");
    }
    let base = format!("mcp__{}__{}", clean(server), clean(tool));
    let keep = MAX_NAME.saturating_sub(suffix.len());
    let mut prefix: String = base.chars().take(keep).collect();
    prefix.push_str(&suffix);
    prefix
}

/// The tools of every running server, for a turn, up to `tool_budget`.
#[must_use]
pub fn turn_tools() -> Vec<TurnTool> {
    let mut out = all_turn_tools();
    out.truncate(tool_budget());
    out
}

/// Starts a server just to list its tools, then stops it.
///
/// # Errors
///
/// Returns an error when the server cannot be started or does not answer the initialize and
/// tool-list requests.
pub fn probe(config: &McpServer) -> Result<Vec<ToolInfo>, Error> {
    Conn::start(config, None, Arc::default()).map(|conn| conn.tool_infos())
}

/// A name with only the characters tool names allow.
fn clean(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Calls a tool, giving up once `stopped` says the turn was stopped. Ok carries its result for
/// the model; Err a failure the model is told about.
///
/// # Errors
///
/// Returns an error when the server is not running, cannot be reached again, the request fails or
/// times out, the turn is stopped, or the tool reports an error.
pub fn call(
    server: &str,
    tool: &str,
    arguments: &Value,
    stopped: &dyn Fn() -> bool,
) -> Result<String, Error> {
    let servers = read_config();
    let config = servers
        .mcp_servers
        .get(server)
        .ok_or("Unknown MCP server")?;
    if !super::oauth::runs_here(server, config)
        || config.disabled_tools.iter().any(|name| name == tool)
    {
        return Err("This MCP server or tool has been disabled".into());
    }
    let entry =
        ensure_entry(server).ok_or_else(|| format!("The MCP server {server} is not running"))?;
    let params = json!({"name": tool, "arguments": arguments});
    let conn = entry.connect()?;
    if !arguments.is_object() || !conn.tools.locked().iter().any(|t| t.name == tool) {
        return Err("Invalid MCP tool or arguments".into());
    }
    // A lost response does not mean the tool failed to execute.
    let result = conn.request("tools/call", params, entry.config.call_timeout(), stopped)?;
    let mut parts: Vec<String> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| match part["type"].as_str() {
            Some("text") => Some(part["text"].as_str().unwrap_or_default().to_string()),
            Some("image") => Some(format_image_part(part)),
            Some("resource") => Some(part["resource"]["text"].as_str().map_or_else(
                || {
                    format!(
                        "(resource {})",
                        part["resource"]["uri"].as_str().unwrap_or_default()
                    )
                },
                String::from,
            )),
            Some("resource_link") => Some(format!(
                "(resource {})",
                part["uri"].as_str().unwrap_or_default()
            )),
            Some(kind) => Some(format!("({kind} content left out)")),
            None => None,
        })
        .filter(|s| !s.is_empty())
        .collect();
    if !result["structuredContent"].is_null() {
        let structured = result["structuredContent"].to_string();
        if !parts.iter().any(|p| p == &structured) {
            parts.push(structured);
        }
    }
    let text = parts.join("\n");
    if result["isError"] == true {
        Err(text.into())
    } else {
        Ok(text)
    }
}

fn format_image_part(part: &Value) -> String {
    let mime = part["mimeType"].as_str().unwrap_or("image/png");
    let Some(data) = part["data"].as_str().filter(|d| !d.is_empty()) else {
        return format!("(image {mime})");
    };
    let ext = match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => "bin",
    };
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) {
        let digest = Sha256::digest(&bytes);
        let mut hash = String::with_capacity(16);
        for byte in &digest[..8] {
            let _ = write!(hash, "{byte:02x}");
        }
        let dir = crate::core::system::dirs().cache.join("mcp-images");
        let path = dir.join(format!("{hash}.{ext}"));
        if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&path, &bytes).is_ok() {
            return format!("(image {mime} saved at {})", path.display());
        }
        return format!("(image {mime}, {} bytes)", bytes.len());
    }
    format!("(image {mime}, {} chars)", data.len())
}

pub(super) enum ConnState {
    Idle,
    Starting,
    Ready(Arc<Conn>),
    Failed(Error, Instant),
}

pub(crate) struct Entry {
    /// The server's name, which its sign-in is kept under.
    pub(super) name: String,
    pub(crate) config: McpServer,
    /// Current connection state; never held across `Conn::start`.
    pub(super) state: Mutex<ConnState>,
    /// Notified whenever `state` leaves `Starting`.
    ready: Condvar,
    /// Where the server's notifications go: the CLIs sharing it. Kept across restarts.
    pub(crate) notices: Notices,
    /// Reference counts for shared resource subscriptions across relay sessions.
    subscriptions: Mutex<HashMap<String, usize>>,
}

/// Listeners for a server's notifications, each by an id its CLI's relay removes it by.
pub(crate) type Notices = Arc<Mutex<Vec<(u64, Sender<Value>)>>>;

/// Passes a notification to every listener, forgetting those that have gone.
pub(super) fn announce(notices: &Notices, notice: &Value) {
    notices
        .locked()
        .retain(|(_, l)| l.send(notice.clone()).is_ok());
}

/// Resets `Entry::state` from `Starting` back to `Idle` if `Conn::start` unwinds.
struct StartGuard<'a> {
    entry: &'a Entry,
    committed: bool,
}

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        if !self.committed {
            let mut state = self.entry.state.locked();
            if matches!(*state, ConnState::Starting) {
                *state = ConnState::Idle;
                self.entry.ready.notify_all();
            }
        }
    }
}

impl Entry {
    pub(crate) fn connect(&self) -> Result<Arc<Conn>, Error> {
        loop {
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                return Err("Patchwork is shutting down".into());
            }
            let mut state = self.state.locked();
            match &*state {
                ConnState::Ready(c) if c.alive() => return Ok(Arc::clone(c)),
                ConnState::Failed(e, at) if at.elapsed() < RETRY_AFTER => return Err(e.clone()),
                ConnState::Starting => {
                    drop(
                        self.ready
                            .wait(state)
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                    );
                    continue;
                }
                ConnState::Idle | ConnState::Ready(_) | ConnState::Failed(_, _) => {
                    *state = ConnState::Starting;
                }
            }
            drop(state);

            let mut guard = StartGuard {
                entry: self,
                committed: false,
            };
            let started = Conn::start(&self.config, Some(&self.name), Arc::clone(&self.notices))
                .map(|conn| {
                    let conn = Arc::new(conn);
                    conn.watch_notifications(&self.notices);
                    conn
                });
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                if let Ok(conn) = &started {
                    conn.stop();
                }
                let mut state = self.state.locked();
                *state = ConnState::Idle;
                guard.committed = true;
                self.ready.notify_all();
                return Err("Patchwork is shutting down".into());
            }
            let mut state = self.state.locked();
            *state = match &started {
                Ok(c) => ConnState::Ready(Arc::clone(c)),
                Err(e) => ConnState::Failed(e.clone(), Instant::now()),
            };
            guard.committed = true;
            self.ready.notify_all();
            return started;
        }
    }

    pub(crate) fn add_subscription(&self, uri: &str) {
        let mut subs = self.subscriptions.locked();
        *subs.entry(uri.to_string()).or_insert(0) += 1;
    }

    pub(crate) fn remove_subscription(&self, uri: &str) -> bool {
        let mut subs = self.subscriptions.locked();
        let Some(count) = subs.get_mut(uri) else {
            return false;
        };
        if *count <= 1 {
            subs.remove(uri);
            true
        } else {
            *count -= 1;
            false
        }
    }

    fn release_subscriptions(&self, uris: &HashSet<String>) {
        let to_unsubscribe: Vec<String> = uris
            .iter()
            .filter(|uri| self.remove_subscription(uri))
            .cloned()
            .collect();
        if to_unsubscribe.is_empty() {
            return;
        }
        let conn = match &*self.state.locked() {
            ConnState::Ready(conn) if conn.alive() => Arc::clone(conn),
            _ => return,
        };
        std::thread::spawn(move || {
            for uri in to_unsubscribe {
                if !conn.alive() || SHUTTING_DOWN.load(Ordering::SeqCst) {
                    break;
                }
                let _ = conn.request(
                    "resources/unsubscribe",
                    json!({"uri": uri}),
                    REQUEST_TIMEOUT.min(Duration::from_secs(5)),
                    &|| SHUTTING_DOWN.load(Ordering::SeqCst),
                );
            }
        });
    }

    pub(super) fn stop(&self) {
        let conn = {
            let mut state = self.state.locked();
            match std::mem::replace(&mut *state, ConnState::Idle) {
                ConnState::Ready(conn) => {
                    self.ready.notify_all();
                    Some(conn)
                }
                other => {
                    *state = other;
                    None
                }
            }
        };
        if let Some(conn) = conn {
            conn.stop();
        }
    }

    fn wait_ready(&self, deadline: Instant) {
        let mut state = self.state.locked();
        while matches!(*state, ConnState::Idle | ConnState::Starting) {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (next, timeout) = self
                .ready
                .wait_timeout(state, left)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
            if timeout.timed_out() {
                break;
            }
        }
    }
}

pub(crate) fn normalize_schema(schema: Value) -> Value {
    if !schema.is_object() {
        return json!({"type": "object", "properties": {}});
    }
    let root = schema.clone();
    let mut visiting = Vec::new();
    let mut normalized = resolve_schema_node(schema, &root, &mut visiting);
    let Some(map) = normalized.as_object_mut() else {
        return json!({"type": "object", "properties": {}});
    };
    let mut props = match map.remove("properties") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let mut required: Vec<String> = map
        .remove("required")
        .and_then(|v| v.as_array().cloned())
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    if let Some(Value::Array(branches)) = map.remove("allOf") {
        for branch in branches {
            if let Value::Object(mut bmap) = branch {
                if let Some(Value::Object(bprops)) = bmap.remove("properties") {
                    for (k, v) in bprops {
                        props.entry(k).or_insert(v);
                    }
                }
                if let Some(Value::Array(breq)) = bmap.remove("required") {
                    for r in breq
                        .into_iter()
                        .filter_map(|v| v.as_str().map(String::from))
                    {
                        if !required.contains(&r) {
                            required.push(r);
                        }
                    }
                }
            }
        }
    }
    for combiner in ["anyOf", "oneOf"] {
        if let Some(Value::Array(branches)) = map.remove(combiner) {
            let mut common_req: Option<Vec<String>> = None;
            for branch in branches {
                if let Value::Object(mut bmap) = branch {
                    if let Some(Value::Object(bprops)) = bmap.remove("properties") {
                        for (k, v) in bprops {
                            props.entry(k).or_insert(v);
                        }
                    }
                    let breq: Vec<String> = bmap
                        .remove("required")
                        .and_then(|v| v.as_array().cloned())
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect();
                    common_req = Some(match common_req {
                        None => breq,
                        Some(prev) => prev.into_iter().filter(|r| breq.contains(r)).collect(),
                    });
                } else {
                    common_req = Some(Vec::new());
                }
            }
            for r in common_req.into_iter().flatten() {
                if !required.contains(&r) {
                    required.push(r);
                }
            }
        }
    }
    map.insert("type".into(), Value::String("object".into()));
    map.insert("properties".into(), Value::Object(props));
    if !required.is_empty() {
        map.insert(
            "required".into(),
            Value::Array(required.into_iter().map(Value::String).collect()),
        );
    }
    normalized
}

fn resolve_json_pointer<'a>(root: &'a Value, pointer: &str) -> Option<&'a Value> {
    let path = pointer.strip_prefix("#/")?;
    let mut cur = root;
    for raw_part in path.split('/') {
        let part = raw_part.replace("~1", "/").replace("~0", "~");
        cur = match cur {
            Value::Object(map) => map.get(&part)?,
            Value::Array(arr) => arr.get(part.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

fn resolve_schema_node(node: Value, root: &Value, visiting: &mut Vec<String>) -> Value {
    match node {
        Value::Object(mut map) => {
            if let Some(Value::String(ref_path)) = map.remove("$ref") {
                if !visiting.contains(&ref_path)
                    && let Some(target) = resolve_json_pointer(root, &ref_path).cloned()
                {
                    visiting.push(ref_path);
                    let mut resolved = resolve_schema_node(target, root, visiting);
                    visiting.pop();
                    if let Value::Object(ref mut rmap) = resolved {
                        for (k, v) in map {
                            if !matches!(k.as_str(), "$schema" | "$defs" | "definitions") {
                                let norm_v = resolve_schema_node(v, root, visiting);
                                rmap.entry(k).or_insert(norm_v);
                            }
                        }
                    }
                    return resolved;
                }
                map.remove("$schema");
                map.remove("$defs");
                map.remove("definitions");
                if map.is_empty() {
                    return json!({"type": "object"});
                }
            }
            map.remove("$schema");
            map.remove("$defs");
            map.remove("definitions");
            if let Some(Value::Object(props)) = map.remove("properties") {
                let props = props
                    .into_iter()
                    .map(|(k, v)| (k, resolve_schema_node(v, root, visiting)))
                    .collect();
                map.insert("properties".into(), Value::Object(props));
            }
            if let Some(items) = map.remove("items") {
                map.insert("items".into(), resolve_schema_node(items, root, visiting));
            }
            if let Some(additional) = map.remove("additionalProperties") {
                let additional = if additional.is_object() {
                    resolve_schema_node(additional, root, visiting)
                } else {
                    additional
                };
                map.insert("additionalProperties".into(), additional);
            }
            for combiner in ["anyOf", "oneOf", "allOf"] {
                if let Some(Value::Array(items)) = map.remove(combiner) {
                    let items = items
                        .into_iter()
                        .map(|item| resolve_schema_node(item, root, visiting))
                        .collect();
                    map.insert(combiner.into(), Value::Array(items));
                }
            }
            Value::Object(map)
        }
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| resolve_schema_node(item, root, visiting))
                .collect(),
        ),
        other => other,
    }
}

struct Tool {
    name: String,
    description: String,
    schema: String,
    read_only: bool,
    ui: Option<String>,
}

impl Tool {
    fn parameters(&self) -> Value {
        serde_json::from_str(&self.schema)
            .unwrap_or_else(|_written_by_us| json!({"type": "object", "properties": {}}))
    }
}

pub(crate) struct Conn {
    transport: Transport,
    tools: Mutex<Vec<Tool>>,
    resources: Mutex<Vec<ResourceInfo>>,
    resource_templates: Mutex<Vec<ResourceTemplateInfo>>,
    prompts: Mutex<Vec<PromptInfo>>,
    next_id: AtomicU64,
    pub(crate) info: Value,
    refresh_listener: Mutex<Option<(u64, Notices)>>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Transport::Http(h) = &self.transport {
            h.close();
        }
        if let Some((id, notices)) = self.refresh_listener.locked().take() {
            notices.locked().retain(|(lid, _)| *lid != id);
        }
    }
}

enum Transport {
    Stdio(StdioServer),
    Http(HttpServer),
}

impl Conn {
    fn start(config: &McpServer, name: Option<&str>, notices: Notices) -> Result<Conn, Error> {
        if SHUTTING_DOWN.load(Ordering::SeqCst) {
            return Err("Patchwork is shutting down".into());
        }
        super::config::validate(config)?;
        let transport = match (&config.command, &config.url) {
            (Some(command), _) => Transport::Stdio(StdioServer::spawn(
                command,
                &config.args,
                &config.env,
                config.cwd.as_deref(),
                notices,
            )?),
            (None, Some(url)) => {
                Transport::Http(HttpServer::new(url, &config.headers, name, notices))
            }
            (None, None) => return Err("No command or URL".into()),
        };
        let mut conn = Conn {
            transport,
            tools: Mutex::new(Vec::new()),
            resources: Mutex::new(Vec::new()),
            resource_templates: Mutex::new(Vec::new()),
            prompts: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            info: Value::Null,
            refresh_listener: Mutex::new(None),
        };
        if SHUTTING_DOWN.load(Ordering::SeqCst) {
            conn.stop();
            return Err("Patchwork is shutting down".into());
        }
        let init = json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "Patchwork", "version": crate::core::system::VERSION},
        });
        conn.info = conn.request("initialize", init, START_TIMEOUT, &|| {
            SHUTTING_DOWN.load(Ordering::SeqCst)
        })?;
        let version = conn.info["protocolVersion"]
            .as_str()
            .ok_or("Missing MCP protocol version")?;
        if !matches!(
            version,
            PROTOCOL | "2025-06-18" | "2025-03-26" | "2024-11-05"
        ) || !conn.info["capabilities"].is_object()
            || !conn.info["serverInfo"].is_object()
        {
            return Err("Unsupported MCP version or invalid initialization response".into());
        }
        if let Transport::Http(h) = &conn.transport {
            h.set_protocol(version);
        }
        conn.notify("notifications/initialized")?;
        if let Transport::Http(h) = &conn.transport {
            h.listen();
        }
        let tools = conn.fetch_tools()?;
        *conn.tools.locked() = tools;
        match conn.fetch_resources() {
            Ok(resources) => *conn.resources.locked() = resources,
            Err(e) => {
                log::warn!(error:% = e; "could not list MCP resources during startup: {{error}}");
            }
        }
        match conn.fetch_resource_templates() {
            Ok(templates) => *conn.resource_templates.locked() = templates,
            Err(e) => {
                log::warn!(error:% = e; "could not list MCP resource templates during startup: {{error}}");
            }
        }
        match conn.fetch_prompts() {
            Ok(prompts) => *conn.prompts.locked() = prompts,
            Err(e) => {
                log::warn!(error:% = e; "could not list MCP prompts during startup: {{error}}");
            }
        }
        Ok(conn)
    }

    fn fetch_tools(&self) -> Result<Vec<Tool>, Error> {
        if self.info["capabilities"]
            .get("tools")
            .is_none_or(Value::is_null)
        {
            return Ok(Vec::new());
        }
        let mut tools = Vec::new();
        let mut seen = HashSet::new();
        let mut names = HashSet::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let mut page = self.request("tools/list", params, START_TIMEOUT, &|| {
                SHUTTING_DOWN.load(Ordering::SeqCst)
            })?;
            for t in page["tools"]
                .as_array_mut()
                .ok_or("Invalid MCP tool list")?
            {
                let Some(name) = t["name"].as_str() else {
                    continue;
                };
                if name.is_empty()
                    || name.chars().any(char::is_control)
                    || !names.insert(name.to_owned())
                    || !t["inputSchema"].is_object()
                {
                    return Err("Invalid or duplicate MCP tool definition".into());
                }
                let name = name.to_owned();
                let schema = normalize_schema(t["inputSchema"].take());
                tools.push(Tool {
                    name,
                    description: t["description"].as_str().unwrap_or_default().into(),
                    schema: schema.to_string(),
                    read_only: t["annotations"]["readOnlyHint"] == true,
                    ui: crate::core::mcp::bridge::apps::template_uri(&t["_meta"]).map(String::from),
                });
            }
            let next = page["nextCursor"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(String::from);
            match next {
                Some(c) if seen.len() < 256 && seen.insert(c.clone()) => cursor = Some(c),
                Some(_) => return Err("Repeated cursor or excessive MCP tool pages".into()),
                None => break,
            }
        }
        Ok(tools)
    }

    fn fetch_resources(&self) -> Result<Vec<ResourceInfo>, Error> {
        if self.info["capabilities"]
            .get("resources")
            .is_none_or(Value::is_null)
        {
            return Ok(Vec::new());
        }
        let mut resources = Vec::new();
        let mut seen = HashSet::new();
        let mut uris = HashSet::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let page = match self.request_raw("resources/list", params, START_TIMEOUT, &|| {
                SHUTTING_DOWN.load(Ordering::SeqCst)
            }) {
                Ok(page) => page,
                Err(RpcError { code: -32601, .. }) => return Ok(Vec::new()),
                Err(e) => return Err(e.message),
            };
            let Some(items) = page["resources"].as_array() else {
                return Err("Invalid MCP resource list".into());
            };
            for r in items {
                let Some(uri) = r["uri"].as_str().filter(|u| !u.is_empty()) else {
                    continue;
                };
                if !uris.insert(uri.to_owned()) {
                    continue;
                }
                resources.push(ResourceInfo {
                    uri: uri.to_owned(),
                    name: r["name"].as_str().unwrap_or(uri).to_owned(),
                    description: r["description"].as_str().unwrap_or_default().to_owned(),
                    mime_type: r["mimeType"].as_str().map(String::from),
                });
            }
            let next = page["nextCursor"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(String::from);
            match next {
                Some(c) if seen.len() < 256 && seen.insert(c.clone()) => cursor = Some(c),
                Some(_) => return Err("Repeated cursor or excessive MCP resource pages".into()),
                None => break,
            }
        }
        Ok(resources)
    }

    fn fetch_resource_templates(&self) -> Result<Vec<ResourceTemplateInfo>, Error> {
        if self.info["capabilities"]
            .get("resources")
            .is_none_or(Value::is_null)
        {
            return Ok(Vec::new());
        }
        let mut templates = Vec::new();
        let mut seen = HashSet::new();
        let mut uris = HashSet::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let page =
                match self.request_raw("resources/templates/list", params, START_TIMEOUT, &|| {
                    SHUTTING_DOWN.load(Ordering::SeqCst)
                }) {
                    Ok(page) => page,
                    Err(RpcError { code: -32601, .. }) => return Ok(Vec::new()),
                    Err(e) => return Err(e.message),
                };
            let Some(items) = page["resourceTemplates"].as_array() else {
                return Err("Invalid MCP resource template list".into());
            };
            for r in items {
                let Some(uri_template) = r["uriTemplate"].as_str().filter(|u| !u.is_empty()) else {
                    continue;
                };
                if !uris.insert(uri_template.to_owned()) {
                    continue;
                }
                templates.push(ResourceTemplateInfo {
                    uri_template: uri_template.to_owned(),
                    name: r["name"].as_str().unwrap_or(uri_template).to_owned(),
                    description: r["description"].as_str().unwrap_or_default().to_owned(),
                    mime_type: r["mimeType"].as_str().map(String::from),
                });
            }
            let next = page["nextCursor"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(String::from);
            match next {
                Some(c) if seen.len() < 256 && seen.insert(c.clone()) => cursor = Some(c),
                Some(_) => {
                    return Err("Repeated cursor or excessive MCP resource template pages".into());
                }
                None => break,
            }
        }
        Ok(templates)
    }

    fn fetch_prompts(&self) -> Result<Vec<PromptInfo>, Error> {
        if self.info["capabilities"]
            .get("prompts")
            .is_none_or(Value::is_null)
        {
            return Ok(Vec::new());
        }
        let mut prompts = Vec::new();
        let mut seen = HashSet::new();
        let mut names = HashSet::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let page = match self.request_raw("prompts/list", params, START_TIMEOUT, &|| {
                SHUTTING_DOWN.load(Ordering::SeqCst)
            }) {
                Ok(page) => page,
                Err(RpcError { code: -32601, .. }) => return Ok(Vec::new()),
                Err(e) => return Err(e.message),
            };
            let Some(items) = page["prompts"].as_array() else {
                return Err("Invalid MCP prompt list".into());
            };
            for p in items {
                let Some(name) = p["name"].as_str().filter(|n| !n.is_empty()) else {
                    continue;
                };
                if !names.insert(name.to_owned()) {
                    continue;
                }
                let arguments = p["arguments"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|arg| arg["name"].as_str().map(String::from))
                    .collect();
                prompts.push(PromptInfo {
                    name: name.to_owned(),
                    description: p["description"].as_str().unwrap_or_default().to_owned(),
                    arguments,
                });
            }
            let next = page["nextCursor"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(String::from);
            match next {
                Some(c) if seen.len() < 256 && seen.insert(c.clone()) => cursor = Some(c),
                Some(_) => return Err("Repeated cursor or excessive MCP prompt pages".into()),
                None => break,
            }
        }
        Ok(prompts)
    }

    fn watch_notifications(self: &Arc<Self>, notices: &Notices) {
        let id = next_listener_id();
        let (tx, rx) = mpsc::channel::<Value>();
        notices.locked().push((id, tx));
        *self.refresh_listener.locked() = Some((id, Arc::clone(notices)));
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || {
            for notice in rx {
                let Some(method) = notice["method"].as_str() else {
                    continue;
                };
                match method {
                    "notifications/tools/list_changed" => {
                        let Some(conn) = weak.upgrade() else {
                            break;
                        };
                        if let Err(e) = conn.refresh_tools() {
                            log::warn!(error:% = e; "could not refresh MCP tools after list_changed: {{error}}");
                        }
                    }
                    "notifications/resources/list_changed" => {
                        let Some(conn) = weak.upgrade() else {
                            break;
                        };
                        if let Err(e) = conn.refresh_resources() {
                            log::warn!(error:% = e; "could not refresh MCP resources after list_changed: {{error}}");
                        }
                    }
                    "notifications/prompts/list_changed" => {
                        let Some(conn) = weak.upgrade() else {
                            break;
                        };
                        if let Err(e) = conn.refresh_prompts() {
                            log::warn!(error:% = e; "could not refresh MCP prompts after list_changed: {{error}}");
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    fn refresh_tools(&self) -> Result<(), Error> {
        let tools = self.fetch_tools()?;
        *self.tools.locked() = tools;
        Ok(())
    }

    fn refresh_resources(&self) -> Result<(), Error> {
        let resources = self.fetch_resources()?;
        *self.resources.locked() = resources;
        if let Ok(templates) = self.fetch_resource_templates() {
            *self.resource_templates.locked() = templates;
        }
        Ok(())
    }

    fn refresh_prompts(&self) -> Result<(), Error> {
        let prompts = self.fetch_prompts()?;
        *self.prompts.locked() = prompts;
        Ok(())
    }

    pub(super) fn tool_infos(&self) -> Vec<ToolInfo> {
        self.tools
            .locked()
            .iter()
            .map(|t| ToolInfo {
                name: t.name.clone(),
                description: t.description.clone(),
            })
            .collect()
    }

    pub(super) fn resource_infos(&self) -> Vec<ResourceInfo> {
        self.resources.locked().clone()
    }

    pub(super) fn resource_template_infos(&self) -> Vec<ResourceTemplateInfo> {
        self.resource_templates.locked().clone()
    }

    pub(super) fn prompt_infos(&self) -> Vec<PromptInfo> {
        self.prompts.locked().clone()
    }

    pub(crate) fn exit_reason(&self) -> String {
        match &self.transport {
            Transport::Stdio(s) => match s.stderr_tail() {
                Some(tail) => format!("The MCP server exited: {tail}"),
                None => "The MCP server exited".into(),
            },
            Transport::Http(_) => "The MCP server disconnected".into(),
        }
    }

    pub(crate) fn ui_template(&self, name: &str) -> Option<String> {
        self.tools
            .locked()
            .iter()
            .find(|t| t.name == name)
            .and_then(|t| t.ui.clone())
    }

    pub(crate) fn alive(&self) -> bool {
        match &self.transport {
            Transport::Stdio(s) => s.alive(),
            Transport::Http(h) => h.alive.load(Ordering::Relaxed),
        }
    }

    pub(super) fn stop(&self) {
        if let Some((id, notices)) = self.refresh_listener.locked().take() {
            notices.locked().retain(|(lid, _)| *lid != id);
        }
        match &self.transport {
            Transport::Stdio(s) => s.stop(),
            Transport::Http(h) => h.close(),
        }
    }

    pub(crate) fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Value, Error> {
        self.request_raw(method, params, timeout, stopped)
            .map_err(|e| e.message)
    }

    pub(crate) fn request_raw(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Value, RpcError> {
        if stopped() {
            return Err(RpcError::internal("The turn was stopped"));
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": method});
        if !params.is_null() {
            message["params"] = params;
        }
        let answer = match &self.transport {
            Transport::Stdio(s) => s.send_request(id, &message).map_err(RpcError::internal)?,
            Transport::Http(h) => h.send_request(id, message, timeout),
        };
        let deadline = Instant::now() + timeout;
        let mut reply = loop {
            match answer.recv_timeout(POLL) {
                Ok(reply) => break reply.map_err(RpcError::internal)?,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(RpcError::internal(self.exit_reason()));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let stop = stopped();
                    if stop || Instant::now() >= deadline {
                        let reason = if stop {
                            "The turn was stopped"
                        } else {
                            "Timed out"
                        };
                        if method != "initialize" {
                            self.cancel(id, reason);
                        }
                        return Err(RpcError::internal(if stop {
                            reason.to_string()
                        } else {
                            format!("The MCP server did not answer in {} s", timeout.as_secs())
                        }));
                    }
                }
            }
        };
        if reply["jsonrpc"] != "2.0"
            || reply["id"].as_u64() != Some(id)
            || reply.get("result").is_some() == reply.get("error").is_some()
            || reply.get("result").is_some_and(|v| !v.is_object())
        {
            return Err(RpcError::internal("Invalid MCP JSON-RPC response"));
        }
        if let Some(error) = reply.get("error") {
            if !error["code"].is_i64() || !error["message"].is_string() {
                return Err(RpcError::internal("Invalid MCP error"));
            }
            let code = error["code"].as_i64().unwrap_or(-32603);
            let message = error["message"]
                .as_str()
                .map_or_else(|| error.to_string(), String::from);
            return Err(RpcError {
                code,
                message: message.into(),
            });
        }
        Ok(reply["result"].take())
    }

    fn notify(&self, method: &str) -> Result<(), Error> {
        let message = json!({"jsonrpc":"2.0","method":method});
        match &self.transport {
            Transport::Stdio(s) => s.send(&message),
            Transport::Http(h) => {
                let status = h.post(&message)?.status();
                if status.is_success() {
                    Ok(())
                } else {
                    Err(format!("The MCP server answered {status} during initialization").into())
                }
            }
        }
    }

    /// Tells the server to stop working on a request nobody waits for any more.
    fn cancel(&self, id: u64, reason: &str) {
        let message = json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id, "reason": reason}});
        match &self.transport {
            Transport::Stdio(s) => {
                s.waiters.locked().remove(&id);
                let _ = s.send(&message);
            }
            Transport::Http(h) => {
                h.cancel(id);
                let h = h.clone();
                std::thread::spawn(move || h.post(&message));
            }
        }
    }
}

/// Where a request's answer arrives.
pub(super) type Answer = mpsc::Receiver<Result<Value, Error>>;
pub(super) type Waiters = Arc<Mutex<HashMap<u64, Sender<Result<Value, Error>>>>>;
