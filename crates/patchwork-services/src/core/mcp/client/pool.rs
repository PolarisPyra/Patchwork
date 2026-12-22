//! The running servers: starting them, their tools, and calling those tools for an API turn.

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{
    CALL_TIMEOUT, HttpServer, MAX_NAME, MAX_TOOLS, McpServer, POLL, PROTOCOL, read_config,
    resolved, RETRY_AFTER, START_TIMEOUT, StdioServer, ToolInfo, TurnTool,
};

/// How long a turn's tool listing waits for cold MCP servers to finish starting before
/// proceeding with whatever servers are ready.
const COLD_START_WAIT: Duration = Duration::from_millis(2500);

static POOL: OnceLock<Mutex<HashMap<String, Arc<Entry>>>> = OnceLock::new();

pub(crate) fn pool() -> std::sync::MutexGuard<'static, HashMap<String, Arc<Entry>>> {
    POOL.get_or_init(Default::default).locked()
}

fn new_entry(name: String, config: McpServer) -> Arc<Entry> {
    Arc::new(Entry {
        name,
        config,
        state: Mutex::new(ConnState::Idle),
        ready: Condvar::new(),
        notices: Arc::default(),
    })
}

/// Ensures `name` has a pool entry matching its current config if it is enabled and runs in
/// Patchwork, returning it so callers (such as the MCP relay) can connect on demand.
pub(crate) fn ensure_entry(name: &str) -> Option<Arc<Entry>> {
    if let Some(entry) = pool().get(name).cloned() {
        return Some(entry);
    }
    let server = read_config().mcp_servers.remove(name)?;
    if !super::oauth::runs_here(name, &server) {
        return None;
    }
    let config = resolved(name, &server);
    let mut pool = pool();
    let entry = pool
        .entry(name.to_string())
        .or_insert_with(|| new_entry(name.to_string(), config));
    Some(Arc::clone(entry))
}

/// The enabled servers, each started if it is not yet, in parallel. A server that failed
/// stays failed until it is changed or restarted, so turns do not wait on it again.
pub(super) fn live_servers() -> Vec<(String, Arc<Conn>)> {
    let servers: BTreeMap<String, McpServer> = read_config()
        .mcp_servers
        .into_iter()
        .filter(|(name, s)| super::oauth::runs_here(name, s))
        .map(|(name, s)| {
            let config = resolved(&name, &s);
            (name, config)
        })
        .collect();
    let entries: Vec<(String, Arc<Entry>)> = {
        let mut pool = pool();
        pool.retain(|name, entry| servers.get(name).is_some_and(|s| *s == entry.config));
        servers
            .into_iter()
            .map(|(name, config)| {
                let entry = Arc::clone(
                    pool.entry(name.clone())
                        .or_insert_with(|| new_entry(name.clone(), config)),
                );
                (name, entry)
            })
            .collect()
    };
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
    let entries: Vec<(String, McpServer, Arc<Entry>)> = {
        let mut pool = pool();
        configured
            .into_iter()
            .map(|(name, server, config)| {
                let matches = pool.get(&name).is_some_and(|e| e.config == config);
                let entry = if matches {
                    Arc::clone(&pool[&name])
                } else {
                    let entry = new_entry(name.clone(), config);
                    pool.insert(name.clone(), Arc::clone(&entry));
                    entry
                };
                (name, server, entry)
            })
            .collect()
    };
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

/// All tools of every running server, without truncation (used when the API harness defers
/// large external catalogs behind on-demand search).
#[must_use]
pub fn all_turn_tools() -> Vec<TurnTool> {
    let mut taken = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (server, config, conn) in ready_servers() {
        for tool in &conn.tools {
            if config.disabled_tools.contains(&tool.name) {
                continue;
            }
            let mut name = format!("mcp__{}__{}", clean(&server), clean(&tool.name));
            name.truncate(MAX_NAME);
            if !taken.insert(name.clone()) {
                continue;
            }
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
    let entry = pool()
        .get(server)
        .cloned()
        .ok_or_else(|| format!("The MCP server {server} is not running"))?;
    let params = json!({"name": tool, "arguments": arguments});
    let conn = entry.connect()?;
    let result = match conn.request("tools/call", params.clone(), CALL_TIMEOUT, stopped) {
        // The server died or dropped the session; one new start, then the call once more.
        Err(e) if !conn.alive() && !stopped() => {
            entry.drop_conn();
            entry
                .connect()?
                .request("tools/call", params, CALL_TIMEOUT, stopped)
                .map_err(|_discarded| e)?
        }
        other => other?,
    };
    let text = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|part| match part["type"].as_str() {
            Some("text") => part["text"].as_str().unwrap_or_default().to_string(),
            Some("resource") => part["resource"]["text"].as_str().map_or_else(
                || {
                    format!(
                        "(resource {})",
                        part["resource"]["uri"].as_str().unwrap_or_default()
                    )
                },
                String::from,
            ),
            Some("resource_link") => {
                format!("(resource {})", part["uri"].as_str().unwrap_or_default())
            }
            Some(kind) => format!("({kind} content left out)"),
            None => String::new(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    let text = if text.is_empty() && !result["structuredContent"].is_null() {
        result["structuredContent"].to_string()
    } else {
        text
    };
    if result["isError"] == true {
        Err(text.into())
    } else {
        Ok(text)
    }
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
    pub(super) config: McpServer,
    /// Current connection state; never held across `Conn::start`.
    pub(super) state: Mutex<ConnState>,
    /// Notified whenever `state` leaves `Starting`.
    ready: Condvar,
    /// Where the server's notifications go: the CLIs sharing it. Kept across restarts.
    pub(crate) notices: Notices,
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
                .map(Arc::new);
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

    /// Waits until this entry is no longer starting, or `deadline` passes.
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

    fn drop_conn(&self) {
        *self.state.locked() = ConnState::Idle;
        self.ready.notify_all();
    }
}

struct Tool {
    name: String,
    description: String,
    /// The tool's input schema as compact JSON. Held as a tree, a server's schemas took
    /// several times the room, for as long as the server runs, though only a turn's request
    /// reads them.
    schema: String,
    read_only: bool,
    /// The `ui://` resource holding the tool's app view, when it has one.
    ui: Option<String>,
}

impl Tool {
    /// The tool's input schema, read back from the JSON it is held as.
    fn parameters(&self) -> Value {
        serde_json::from_str(&self.schema)
            .unwrap_or_else(|_written_by_us| json!({"type": "object", "properties": {}}))
    }
}

pub(crate) struct Conn {
    transport: Transport,
    tools: Vec<Tool>,
    next_id: AtomicU64,
    /// The server's answer to `initialize`, given again to the CLIs that share it.
    pub(crate) info: Value,
}

enum Transport {
    Stdio(StdioServer),
    Http(HttpServer),
}

impl Conn {
    fn start(config: &McpServer, name: Option<&str>, notices: Notices) -> Result<Conn, Error> {
        let transport = match (&config.command, &config.url) {
            (Some(command), _) => Transport::Stdio(StdioServer::spawn(
                command,
                &config.args,
                &config.env,
                notices,
            )?),
            (None, Some(url)) => {
                Transport::Http(HttpServer::new(url, &config.headers, name, notices))
            }
            (None, None) => return Err("No command or URL".into()),
        };
        let mut conn = Conn {
            transport,
            tools: Vec::new(),
            next_id: AtomicU64::new(1),
            info: Value::Null,
        };
        let init = json!({
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "Patchwork", "version": crate::core::system::VERSION},
        });
        conn.info = conn
            .request("initialize", init, START_TIMEOUT, &|| false)
            .map_err(|e| conn.explain(e))?;
        conn.notify("notifications/initialized");
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let mut page = conn
                .request("tools/list", params, START_TIMEOUT, &|| false)
                .map_err(|e| conn.explain(e))?;
            for t in page["tools"].as_array_mut().into_iter().flatten() {
                let Some(name) = t["name"].as_str() else {
                    continue;
                };
                let name = name.to_owned();
                let mut schema = t["inputSchema"].take();
                if !schema.is_object() {
                    schema = json!({"type": "object", "properties": {}});
                }
                // Some endpoints refuse a tool whose parameters name their JSON Schema dialect.
                if let Some(schema) = schema.as_object_mut() {
                    schema.remove("$schema");
                }
                conn.tools.push(Tool {
                    name,
                    description: t["description"].as_str().unwrap_or_default().into(),
                    schema: schema.to_string(),
                    read_only: t["annotations"]["readOnlyHint"] == true,
                    ui: crate::core::mcp::bridge::apps::template_uri(&t["_meta"]).map(String::from),
                });
            }
            cursor = page["nextCursor"].as_str().map(String::from);
            if cursor.is_none() {
                break;
            }
        }
        Ok(conn)
    }

    pub(super) fn tool_infos(&self) -> Vec<ToolInfo> {
        self.tools
            .iter()
            .map(|t| ToolInfo {
                name: t.name.clone(),
                description: t.description.clone(),
            })
            .collect()
    }

    /// The resource holding the app view of the tool `name`, when it has one.
    pub(crate) fn ui_template(&self, name: &str) -> Option<&str> {
        self.tools
            .iter()
            .find(|t| t.name == name)
            .and_then(|t| t.ui.as_deref())
    }

    pub(super) fn alive(&self) -> bool {
        match &self.transport {
            Transport::Stdio(s) => s.alive(),
            Transport::Http(h) => h.alive.load(Ordering::Relaxed),
        }
    }

    /// A start failure, with the end of the server's stderr when it has any.
    fn explain(&self, error: Error) -> Error {
        match &self.transport {
            Transport::Stdio(s) => {
                let tail = s.stderr.locked();
                match tail.trim() {
                    "" => error,
                    tail => format!("{error}: {tail}").into(),
                }
            }
            Transport::Http(_) => error,
        }
    }

    /// Sends a request and waits for its answer. A request that runs out of time, or whose turn
    /// is stopped, is cancelled at the server.
    pub(crate) fn request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Value, Error> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": method});
        // A request without params leaves them out; some servers refuse a null.
        if !params.is_null() {
            message["params"] = params;
        }
        let answer = match &self.transport {
            Transport::Stdio(s) => s.send_request(id, &message)?,
            Transport::Http(h) => h.send_request(id, message),
        };
        let deadline = Instant::now() + timeout;
        let mut reply = loop {
            match answer.recv_timeout(POLL) {
                Ok(reply) => break reply?,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("The MCP server exited".into());
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let stop = stopped();
                    if stop || Instant::now() >= deadline {
                        let reason = if stop {
                            "The turn was stopped"
                        } else {
                            "Timed out"
                        };
                        self.cancel(id, reason);
                        return Err(if stop {
                            reason.into()
                        } else {
                            format!("The MCP server did not answer in {} s", timeout.as_secs())
                                .into()
                        });
                    }
                }
            }
        };
        if let Some(error) = reply.get("error") {
            return Err((error["message"]
                .as_str()
                .map_or_else(|| error.to_string(), String::from))
            .into());
        }
        Ok(reply["result"].take())
    }

    fn notify(&self, method: &str) {
        let message = json!({"jsonrpc": "2.0", "method": method});
        match &self.transport {
            Transport::Stdio(s) => {
                let _ = s.send(&message);
            }
            Transport::Http(h) => {
                let _ = h.post(&message);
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
                let h = h.clone();
                std::thread::spawn(move || h.post(&message));
            }
        }
    }
}

/// Where a request's answer arrives.
pub(super) type Answer = mpsc::Receiver<Result<Value, Error>>;
pub(super) type Waiters = Arc<Mutex<HashMap<u64, Sender<Result<Value, Error>>>>>;
