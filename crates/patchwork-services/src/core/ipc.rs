use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::core::Error;

pub(crate) const RELAY_FILE: &str = "mcp-relay.json";

static RELAY_READY: AtomicBool = AtomicBool::new(false);
/// Set once the relay listens, or has failed to start.
static RELAY_SETTLED: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static ENDPOINT: OnceLock<Value> = OnceLock::new();
static HANDLERS: OnceLock<Handlers> = OnceLock::new();
static DROPPED_CLIENTS: AtomicU64 = AtomicU64::new(0);
static UNMAPPED_TOOLS: AtomicU64 = AtomicU64::new(0);
static HOOK_PARSE_FAILURES: AtomicU64 = AtomicU64::new(0);

const HELLO_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
const KEEPALIVE_EVERY: Duration = Duration::from_secs(5);
const HELLO_LIMIT: u64 = 32 * 1024 * 1024;
const MAX_CLIENTS: usize = 512;

type RpcHandler = Box<dyn Fn(&Value) -> Value + Send + Sync>;
type HookHandler = Box<dyn Fn(&Value, &dyn Fn() -> bool) -> Value + Send + Sync>;
type McpSessionHandler =
    Box<dyn Fn(TcpStream, BufReader<TcpStream>, &str, Option<&str>) + Send + Sync>;

pub(crate) struct Handlers {
    pub hook: HookHandler,
    pub desktop: RpcHandler,
    pub raise: Box<dyn Fn() + Send + Sync>,
    pub mcp: McpSessionHandler,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RelayDiagnostics {
    pub dropped_clients: u64,
    pub unmapped_tools: u64,
    pub hook_parse_failures: u64,
}

pub fn relay_diagnostics() -> RelayDiagnostics {
    RelayDiagnostics {
        dropped_clients: DROPPED_CLIENTS.load(Ordering::Relaxed),
        unmapped_tools: UNMAPPED_TOOLS.load(Ordering::Relaxed),
        hook_parse_failures: HOOK_PARSE_FAILURES.load(Ordering::Relaxed),
    }
}

impl std::fmt::Debug for Handlers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handlers").finish_non_exhaustive()
    }
}

pub(crate) fn install(handlers: Handlers) {
    let _ = HANDLERS.set(handlers);
}

pub(crate) fn start(owns_data: bool) {
    std::thread::spawn(|| {
        if let Err(e) = serve() {
            log::warn!(error:% = e; "MCP relay for the CLIs did not start: {{error}}");
            settle_relay();
        }
    });
    #[cfg(unix)]
    if owns_data {
        let data_dir = crate::core::system::dirs().data.clone();
        let _ = std::thread::Builder::new()
            .name("wake-socket".into())
            .spawn(move || {
                if let Err(e) = serve_wake_socket(&data_dir) {
                    log::warn!(error:% = e; "fast wake socket did not start: {{error}}");
                }
            });
    }
    #[cfg(not(unix))]
    let _ = owns_data;
}

#[cfg(unix)]
fn serve_wake_socket(data_dir: &std::path::Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let path = data_dir.join(crate::core::system::processes::instance::WAKE_SOCKET);
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    let expected_app = crate::core::system::processes::instance::identity();
    let timeout = Duration::from_millis(200);
    for mut stream in listener.incoming().flatten() {
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let mut line = String::new();
        let read = std::io::Read::take(&mut BufReader::new(&stream), 4096).read_line(&mut line);
        if read.is_err() || !line.ends_with('\n') {
            continue;
        }
        if line.trim_end_matches('\n').strip_prefix("raise ") != Some(expected_app.as_str()) {
            let _ = writeln!(stream, "wrong-app");
            continue;
        }
        if let Some(handlers) = HANDLERS.get() {
            (handlers.raise)();
            let _ = writeln!(stream, "raised");
        }
    }
    Ok(())
}

fn settle_relay() {
    let (settled, changed) = &RELAY_SETTLED;
    *settled.lock().unwrap_or_else(PoisonError::into_inner) = true;
    changed.notify_all();
}

/// Blocks until the relay listens or has failed to start, for at most `limit`.
///
/// An agent started before then gets neither Patchwork's MCP server nor its permission hooks.
pub(crate) fn wait_for_relay(limit: Duration) {
    let (settled, changed) = &RELAY_SETTLED;
    let settled = settled.lock().unwrap_or_else(PoisonError::into_inner);
    let (settled, _) = changed
        .wait_timeout_while(settled, limit, |settled| !*settled)
        .unwrap_or_else(PoisonError::into_inner);
    if !*settled {
        log::warn!("the MCP relay is slow to start, so agents start without it");
    }
}

pub fn relay_file() -> Option<PathBuf> {
    RELAY_READY
        .load(Ordering::Relaxed)
        .then(|| crate::core::system::dirs().state.join(RELAY_FILE))
}

#[must_use]
pub fn own_relay_file() -> Option<PathBuf> {
    let port = relay_endpoint()?["port"].as_u64()?;
    relay_file().map(|file| file.with_file_name(format!("mcp-relay-{port}.json")))
}

pub fn relay_endpoint() -> Option<Value> {
    ENDPOINT.get().cloned()
}

pub(crate) fn relay_path() -> Option<PathBuf> {
    let folders = crate::core::system::Dirs::new(
        &dirs::config_dir()?,
        &dirs::data_local_dir()?,
        &dirs::cache_dir()?,
    );
    Some(folders.state.join(RELAY_FILE))
}

fn sweep_relay_files(state: &std::path::Path) {
    for entry in std::fs::read_dir(state).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let port = name
            .to_str()
            .and_then(|n| n.strip_prefix("mcp-relay-")?.strip_suffix(".json"))
            .and_then(|p| p.parse::<u16>().ok());
        let Some(port) = port else { continue };
        let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        if TcpStream::connect_timeout(&address, std::time::Duration::from_millis(200)).is_err() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn same_token(given: &str, token: &str) -> bool {
    given.len() == token.len()
        && given
            .bytes()
            .zip(token.bytes())
            .fold(0, |differing, (a, b)| differing | (a ^ b))
            == 0
}

fn serve() -> Result<(), Error> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = uuid::Uuid::new_v4().simple().to_string();
    let endpoint = json!({"port": port, "token": token});
    let _ = ENDPOINT.set(endpoint.clone());
    crate::core::system::ssh::set_relay_port(port);
    crate::core::system::processes::instance::listens(&endpoint);
    let state = &crate::core::system::dirs().state;
    sweep_relay_files(state);
    let written = [RELAY_FILE.to_string(), format!("mcp-relay-{port}.json")]
        .iter()
        .try_for_each(|name| {
            crate::core::system::files::paths::write_private(
                &state.join(name),
                &endpoint.to_string(),
            )
        });
    match written {
        Ok(()) => RELAY_READY.store(true, Ordering::Relaxed),
        Err(e) => log::warn!(error:% = e; "MCP servers are not shared with the CLIs: {{error}}"),
    }
    settle_relay();
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        if open.fetch_add(1, Ordering::Relaxed) >= MAX_CLIENTS {
            open.fetch_sub(1, Ordering::Relaxed);
            let dropped = DROPPED_CLIENTS.fetch_add(1, Ordering::Relaxed) + 1;
            log::warn!(
                limit = MAX_CLIENTS,
                dropped;
                "IPC relay reached client limit ({{limit}}); dropped connection (#{{dropped}})"
            );
            continue;
        }
        let (token, open) = (token.clone(), Arc::clone(&open));
        std::thread::spawn(move || {
            serve_client(stream, &token);
            open.fetch_sub(1, Ordering::Relaxed);
        });
    }
    Ok(())
}

fn serve_client(stream: TcpStream, token: &str) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let _ = stream.set_read_timeout(Some(HELLO_WAIT));
    let mut reader = BufReader::new(reader_stream);
    let mut first = String::new();
    let read = std::io::Read::take(&mut reader, HELLO_LIMIT).read_line(&mut first);
    if read.is_err() || !first.ends_with('\n') {
        return;
    }
    let Ok(hello) = serde_json::from_str::<Value>(&first) else {
        return;
    };
    if !same_token(hello["token"].as_str().unwrap_or_default(), token) {
        return;
    }
    let _ = stream.set_read_timeout(None);
    if hello["raise"] == true {
        let Some(handlers) = HANDLERS.get() else {
            return;
        };
        (handlers.raise)();
        let mut stream = stream;
        let _ = writeln!(stream, "raised");
        return;
    }
    if let Some(prompt) = hello["askpass"].as_str() {
        let answer = crate::core::source_control::answer_askpass(prompt);
        let mut stream = stream;
        let _ = writeln!(stream, "{}", json!({"answer": answer}));
        return;
    }
    if !hello["hook_diagnostic"].is_null() {
        let diag = &hello["hook_diagnostic"];
        let event = diag["event"].as_str().unwrap_or_default();
        let agent = diag["agent"].as_str().unwrap_or_default();
        let detail = diag["detail"].as_str().unwrap_or_default();
        match event {
            "unmapped_tool" => {
                UNMAPPED_TOOLS.fetch_add(1, Ordering::Relaxed);
                log::warn!(agent, tool = detail; "permission hook saw unmapped tool {{tool}} for {{agent}}");
            }
            "parse_failure" => {
                HOOK_PARSE_FAILURES.fetch_add(1, Ordering::Relaxed);
                log::warn!(agent, error = detail; "permission hook could not parse input for {{agent}}: {{error}}");
            }
            _ => {}
        }
        let mut stream = stream;
        let _ = writeln!(stream, "{{}}");
        return;
    }
    if !hello["hook"].is_null() {
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_read_timeout(Some(Duration::from_millis(1)));
        let write_state = Mutex::new((stream, Instant::now()));
        let alive = || {
            let Ok(mut state) = write_state.lock() else {
                return false;
            };
            let mut buf = [0u8; 1];
            match state.0.peek(&mut buf) {
                Ok(0) => return false,
                Err(e) if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return false;
                }
                _ => {}
            }
            if state.1.elapsed() >= KEEPALIVE_EVERY {
                if writeln!(state.0, "{{\"keepalive\":true}}").is_err() || state.0.flush().is_err()
                {
                    return false;
                }
                state.1 = Instant::now();
            }
            true
        };
        let answer = HANDLERS
            .get()
            .map_or(json!({"deny": "Patchwork is still starting"}), |h| {
                (h.hook)(&hello["hook"], &alive)
            });
        if let Ok(mut state) = write_state.lock() {
            let _ = writeln!(state.0, "{answer}");
            let _ = state.0.flush();
        }
        return;
    }
    if !hello["desktop"].is_null() {
        let answer = HANDLERS
            .get()
            .map_or(json!({"error": "Patchwork is still starting"}), |h| {
                (h.desktop)(&hello["desktop"])
            });
        let mut stream = stream;
        let _ = writeln!(stream, "{answer}");
        return;
    }
    let Some(handlers) = HANDLERS.get() else {
        return;
    };
    let server = hello["server"].as_str().unwrap_or_default();
    let chat = hello["chat"].as_str();
    (handlers.mcp)(stream, reader, server, chat);
}
