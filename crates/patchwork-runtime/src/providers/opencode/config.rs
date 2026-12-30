//! OpenCode binary lookup, 1.x/2.x database compatibility check, auth, and model listing.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::providers::core::{
    AgentKind, AgentStatus, ModelOption, PROBE_TIMEOUT, command_at, find_binary, located_or,
    probe_at, probe_command, version_output,
};
use crate::providers::opencode::server::{Api, Server};
use crate::platform::Locked;
use crate::platform::files::paths::home_dir;
#[cfg(feature = "sqlite")]
use rusqlite::{Connection, OpenFlags};

/// `opencode` on PATH or in the usual install folders, else where its installer puts it.
#[must_use]
pub fn opencode_bin() -> Option<PathBuf> {
    located_or(AgentKind::OpenCode, || {
        find_binary("opencode").or_else(|| {
            home_dir()
                .map(|h| {
                    h.join(".opencode/bin")
                        .join(format!("opencode{}", std::env::consts::EXE_SUFFIX))
                })
                .filter(|p| p.is_file())
        })
    })
}

/// The database OpenCode 1.x and 2.x share, in OpenCode's data folder.
pub const SHARED_DATABASE: &str = "opencode.db";

/// The database Patchwork gives OpenCode 1.x when it cannot open the shared one.
pub const V1_DATABASE: &str = "opencode-v1.db";

/// OpenCode's data folder, where both databases live.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    home_dir().map(|h| h.join(".local/share/opencode"))
}

/// Whether the OpenCode in use is a 1.x that cannot open the shared database.
///
/// 1.x opens only a database with a `session` table. Once OpenCode 2 has migrated the shared
/// database to `session_v2`, giving 1.x its own database lets it run without being updated.
#[cfg(feature = "sqlite")]
#[must_use]
pub fn needs_own_database() -> bool {
    let Some(shared) = data_dir().map(|dir| dir.join(SHARED_DATABASE)) else {
        return false;
    };
    if !shared.is_file() || major_version() != 1 {
        return false;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let tables: Vec<String> = Connection::open_with_flags(shared, flags)
        .and_then(|conn| {
            conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?
                .query_map([], |row| row.get(0))?
                .collect()
        })
        .unwrap_or_default();
    !tables.is_empty() && !tables.iter().any(|name| name == "session")
}

/// Whether the OpenCode in use is a 1.x that cannot open the shared database: never, in a build
/// that cannot read the database, such as the helper on an SSH host, which starts no OpenCode.
#[cfg(not(feature = "sqlite"))]
#[must_use]
pub fn needs_own_database() -> bool {
    false
}

/// Checks whether the OpenCode CLI is installed and usable.
pub fn auth(status: &mut AgentStatus) {
    status.signed_in = opencode_bin().is_some();
    status.detail = if status.signed_in {
        "Using the OpenCode CLI — run `opencode auth login` to add providers".into()
    } else {
        "OpenCode CLI is not installed".into()
    };
}

/// The models OpenCode can use with the providers it is signed in to, as `provider/model`.
#[must_use]
pub fn models() -> Vec<ModelOption> {
    catalog().1
}

/// OpenCode's default model and official model catalog, including each model's supported variants
/// and context window when OpenCode exposes them.
#[must_use]
pub fn catalog() -> (Option<String>, Vec<ModelOption>) {
    let Some(bin) = opencode_bin() else {
        return (None, Vec::new());
    };
    if major_version() >= 2 {
        if let Some(found) = api_catalog(&bin).or_else(|| serve_catalog(&bin)) {
            return found;
        }
    } else if let Some(verbose) = verbose_models(&bin) {
        return (None, verbose);
    }
    (None, plain_models(&bin))
}

fn api_catalog(bin: &Path) -> Option<(Option<String>, Vec<ModelOption>)> {
    let listed = probe_command(
        command_at(bin),
        &["api", "GET", "/api/model"],
        PROBE_TIMEOUT,
        |_| false,
    )
    .filter(|p| p.success)?;
    let body: Value = serde_json::from_str(listed.stdout.trim()).ok()?;
    let models = parse_api_models(&body);
    if models.is_empty() {
        return None;
    }
    let default = probe_command(
        command_at(bin),
        &["api", "GET", "/api/model/default"],
        Duration::from_secs(3),
        |_| false,
    )
    .filter(|p| p.success)
    .and_then(|p| serde_json::from_str::<Value>(p.stdout.trim()).ok())
    .and_then(|v| parse_api_default(&v));
    Some((default, models))
}

fn serve_catalog(bin: &Path) -> Option<(Option<String>, Vec<ModelOption>)> {
    let server = Server::start_with(&bin.to_string_lossy(), None, Duration::from_secs(5)).ok()?;
    let api = Api::new(&server.url, &server.password);
    let models = wait_for_models(&api, Duration::from_secs(4));
    if models.is_empty() {
        return None;
    }
    let default = api
        .get("/api/model/default")
        .ok()
        .and_then(|v| parse_api_default(&v));
    Some((default, models))
}

/// Polls `/api/model` until it lists models, or `timeout` passes.
pub(crate) fn wait_for_models(api: &Api, timeout: Duration) -> Vec<ModelOption> {
    let started = Instant::now();
    loop {
        let models = api
            .get("/api/model")
            .ok()
            .map(|body| parse_api_models(&body))
            .unwrap_or_default();
        if !models.is_empty() || started.elapsed() >= timeout {
            return models;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub(super) fn parse_api_models(body: &Value) -> Vec<ModelOption> {
    body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["enabled"].as_bool() != Some(false))
        .filter_map(|item| {
            let provider = item["providerID"].as_str()?.trim();
            let id = item["id"]
                .as_str()
                .or_else(|| item["modelID"].as_str())?
                .trim();
            if provider.is_empty() || id.is_empty() {
                return None;
            }
            let full_id = format!("{provider}/{id}");
            let efforts = parse_variants(item.get("variants"));
            let context_window = item["limit"]["context"].as_u64().filter(|&n| n > 0);
            let mut option = ModelOption::listed(full_id.clone(), full_id);
            option.efforts = efforts;
            option.context_window = context_window;
            Some(option)
        })
        .collect()
}

pub(super) fn parse_variants(value: Option<&Value>) -> Option<Vec<String>> {
    match value? {
        Value::Array(list) => {
            let mut out = Vec::new();
            for item in list {
                if let Some(id) = item
                    .as_str()
                    .or_else(|| item["id"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    && !out.iter().any(|seen| seen == id)
                {
                    out.push(id.to_string());
                }
            }
            Some(out)
        }
        Value::Object(map) => {
            let out: Vec<String> = map
                .keys()
                .map(|k| k.trim())
                .filter(|k| !k.is_empty())
                .map(String::from)
                .collect();
            Some(out)
        }
        _ => None,
    }
}

fn parse_api_default(body: &Value) -> Option<String> {
    let data = &body["data"];
    let provider = data["providerID"].as_str()?.trim();
    let id = data["id"]
        .as_str()
        .or_else(|| data["modelID"].as_str())?
        .trim();
    (!provider.is_empty() && !id.is_empty()).then(|| format!("{provider}/{id}"))
}

fn verbose_models(bin: &Path) -> Option<Vec<ModelOption>> {
    let mut cmd = command_at(bin);
    if needs_own_database() {
        cmd.env("OPENCODE_DB", V1_DATABASE);
    }
    let listed = probe_command(cmd, &["models", "--verbose"], PROBE_TIMEOUT, |_| false)
        .filter(|p| p.success)?;
    let mut out = Vec::new();
    let mut lines = listed.stdout.lines().peekable();
    while let Some(line) = lines.next() {
        let id = line.trim();
        if !id.contains('/') || id.contains(char::is_whitespace) {
            continue;
        }
        let mut json_buf = String::new();
        if lines
            .peek()
            .is_some_and(|next| next.trim_start().starts_with('{'))
        {
            let mut depth = 0_i32;
            for next in lines.by_ref() {
                json_buf.push_str(next);
                for ch in next.chars() {
                    if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                if depth <= 0 {
                    break;
                }
            }
        }
        let meta = serde_json::from_str::<Value>(&json_buf).ok();
        let efforts = meta
            .as_ref()
            .and_then(|v| parse_variants(v.get("variants")));
        let context_window = meta
            .as_ref()
            .and_then(|v| v["limit"]["context"].as_u64())
            .filter(|&n| n > 0);
        let mut option = ModelOption::listed(id, id);
        option.efforts = efforts;
        option.context_window = context_window;
        out.push(option);
    }
    (!out.is_empty()).then_some(out)
}

fn plain_models(bin: &Path) -> Vec<ModelOption> {
    let mut cmd = command_at(bin);
    if needs_own_database() {
        cmd.env("OPENCODE_DB", V1_DATABASE);
    }
    let Some(listed) =
        probe_command(cmd, &["models"], PROBE_TIMEOUT, |_| false).filter(|p| p.success)
    else {
        return Vec::new();
    };
    listed
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| line.contains('/') && !line.contains(char::is_whitespace))
        .map(|id| ModelOption::listed(id, id))
        .collect()
}

/// The CLI's major version, re-read only when the binary changes.
#[must_use]
pub fn major_version() -> u32 {
    static MAJOR: Mutex<Option<(BinaryKey, u32)>> = Mutex::new(None);
    let bin = opencode_bin();
    let key = bin.clone().map(|bin| {
        let modified = std::fs::metadata(&bin).and_then(|m| m.modified()).ok();
        (bin, modified)
    });
    let mut cached = MAJOR.locked();
    if let Some((_, major)) = cached.as_ref().filter(|(k, _)| *k == key) {
        return *major;
    }
    let major = bin
        .and_then(|bin| version_output(&bin, || probe_at(&bin, &["--version"])))
        .and_then(|stdout| {
            stdout
                .split_whitespace()
                .find_map(|w| w.trim_start_matches('v').split('.').next()?.parse().ok())
        })
        .unwrap_or(1);
    *cached = Some((key, major));
    major
}

type BinaryKey = Option<(PathBuf, Option<std::time::SystemTime>)>;
