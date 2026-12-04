//! Code mode's durable records of executions and snippets.
//!
//! Each execution's source, the calls it made with their results,
//! its steps and how it ended, kept beside the session so an execution cut short can be resumed
//! by replaying what it already did, and undone call by call. Also the snippets a project saved.

// Rust guideline compliant 2026-10-09

use std::fmt::Write as _;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::harness::Error;

/// Executions kept per session; the oldest that have ended go first.
pub const MAX_EXECUTIONS: usize = 50;

/// How long a paused execution waits to be resumed before it is rejected.
pub const PAUSED_TTL_MS: u64 = 24 * 60 * 60 * 1000;

/// The largest value, serialized, an execution records: a call's arguments or result, a step's
/// value, the result, or the source.
pub const MAX_DURABLE_VALUE_BYTES: usize = 1_000_000;

/// Where an execution stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    Completed,
    Failed,
    /// Cut short before it finished, as when the turn was stopped while a call waited for
    /// approval; it can be resumed.
    Paused,
    /// The user denied one of its calls, or it waited too long to be resumed.
    Rejected,
    RolledBack,
}

impl Status {
    /// Whether the execution can run again from its record.
    #[must_use]
    pub fn resumable(self) -> bool {
        matches!(self, Status::Paused | Status::Failed)
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Status::Running => "running",
            Status::Completed => "completed",
            Status::Failed => "failed",
            Status::Paused => "paused",
            Status::Rejected => "rejected",
            Status::RolledBack => "rolled back",
        }
    }
}

/// How to undo a call that changed a file: the file as it was before, or None when it did not
/// exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revert {
    pub path: PathBuf,
    pub before: Option<String>,
}

impl Revert {
    /// What restoring `path` needs, read now, before a call changes it. None when the file is
    /// too large to record.
    #[must_use]
    pub fn capture(path: &Path) -> Option<Revert> {
        let before = match std::fs::read(path) {
            Ok(bytes) if bytes.len() * 4 / 3 > MAX_DURABLE_VALUE_BYTES => return None,
            Ok(bytes) => Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return None,
        };
        Some(Revert {
            path: path.to_path_buf(),
            before,
        })
    }

    /// Puts the file back as it was.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be written or removed.
    pub fn apply(&self) -> Result<(), Error> {
        match &self.before {
            Some(data) => {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|e| e.to_string())?;
                std::fs::write(&self.path, bytes).map_err(|e| e.to_string())?;
            }
            None => match std::fs::remove_file(&self.path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string().into()),
            },
        }
        Ok(())
    }
}

/// A tool call an execution made, in the order it made them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordedCall {
    pub tool: String,
    pub args: Value,
    pub output: String,
    pub error: bool,
    #[serde(default)]
    pub revert: Option<Revert>,
    #[serde(default)]
    pub reverted: bool,
}

/// One execution of a script.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Execution {
    pub id: String,
    pub code: String,
    pub status: Status,
    pub created_ms: u64,
    pub updated_ms: u64,
    #[serde(default)]
    pub calls: Vec<RecordedCall>,
    #[serde(default)]
    pub steps: BTreeMap<String, Value>,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub logs: Vec<String>,
}

impl Execution {
    #[must_use]
    pub fn new(code: String) -> Self {
        let now = crate::platform::now_ms();
        Execution {
            id: format!("exec_{}", &uuid::Uuid::new_v4().simple().to_string()[..12]),
            code,
            status: Status::Running,
            created_ms: now,
            updated_ms: now,
            calls: Vec::new(),
            steps: BTreeMap::new(),
            result: None,
            error: None,
            logs: Vec::new(),
        }
    }
}

/// Why a value cannot be recorded: it is larger than an execution keeps.
///
/// # Errors
///
/// Returns an error naming `what` when its JSON is over `MAX_DURABLE_VALUE_BYTES`.
pub fn check_size(what: &str, value: &Value) -> Result<(), String> {
    let len = value.to_string().len();
    if len > MAX_DURABLE_VALUE_BYTES {
        Err(format!(
            "{what} is {len} characters as JSON, more than the {MAX_DURABLE_VALUE_BYTES} an execution records"
        ))
    } else {
        Ok(())
    }
}

/// A session's executions, each a JSON file in one folder.
#[derive(Debug)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Store { dir }
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        let valid = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        valid.then(|| self.dir.join(format!("{id}.json")))
    }

    /// Writes the record, with its time of change.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be written.
    pub fn save(&self, execution: &mut Execution) -> Result<(), Error> {
        execution.updated_ms = crate::platform::now_ms();
        let path = self.path(&execution.id).ok_or("Bad execution id")?;
        let text = serde_json::to_string(execution).map_err(|e| e.to_string())?;
        crate::platform::files::paths::write_private(&path, &text)
    }

    /// The execution `id`. One still marked running was cut short when its process ended, so it
    /// reads as paused; one paused longer than `PAUSED_TTL_MS` reads as rejected.
    #[must_use]
    pub fn load(&self, id: &str) -> Option<Execution> {
        let text = std::fs::read_to_string(self.path(id)?).ok()?;
        let mut execution: Execution = serde_json::from_str(&text).ok()?;
        if execution.status == Status::Running {
            execution.status = Status::Paused;
        }
        if execution.status == Status::Paused
            && crate::platform::now_ms().saturating_sub(execution.updated_ms) > PAUSED_TTL_MS
        {
            execution.status = Status::Rejected;
            execution.error = Some("It waited more than a day to be resumed".into());
        }
        Some(execution)
    }

    /// Every execution, newest first.
    #[must_use]
    pub fn list(&self) -> Vec<Execution> {
        let mut all: Vec<Execution> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let id = name.to_str()?.strip_suffix(".json")?;
                self.load(id)
            })
            .collect();
        all.sort_by_key(|a| std::cmp::Reverse(a.created_ms));
        all
    }

    /// Deletes an execution's record.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no such execution or it cannot be deleted.
    pub fn delete(&self, id: &str) -> Result<(), Error> {
        let path = self.path(id).ok_or("Bad execution id")?;
        std::fs::remove_file(path)
            .map_err(|e| format!("Execution {id} cannot be deleted: {e}").into())
    }

    /// Deletes the oldest executions that have ended, past `MAX_EXECUTIONS`. Paused ones stay
    /// until they are resumed or expire.
    pub fn prune(&self) {
        let all = self.list();
        let excess = all.len().saturating_sub(MAX_EXECUTIONS);
        for execution in all
            .iter()
            .rev()
            .filter(|e| !matches!(e.status, Status::Running | Status::Paused))
            .take(excess)
        {
            let _ = self.delete(&execution.id);
        }
    }
}

/// A saved snippet: the body of an async function given `input`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snippet {
    pub source: String,
    #[serde(default)]
    pub description: String,
}

/// A project's snippets, kept in one file named after the project's folder.
#[derive(Debug)]
pub struct Snippets {
    path: PathBuf,
}

impl Snippets {
    #[must_use]
    pub fn new(dir: &Path, root: &Path) -> Self {
        use sha2::Digest as _;
        let hash = sha2::Sha256::digest(root.to_string_lossy().as_bytes());
        let name = hash.iter().take(8).fold(String::new(), |mut name, b| {
            let _ = write!(name, "{b:02x}");
            name
        });
        Snippets {
            path: dir.join(format!("{name}.json")),
        }
    }

    #[must_use]
    pub fn all(&self) -> BTreeMap<String, Snippet> {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Saves a snippet, over one of the same name.
    ///
    /// # Errors
    ///
    /// Returns an error when the name is not an identifier-like name or the file cannot be written.
    pub fn save(&self, name: &str, snippet: Snippet) -> Result<(), Error> {
        let valid = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        if !valid {
            return Err("A snippet's name is letters, digits, _, - and ., at most 64".into());
        }
        check_size("The snippet", &Value::String(snippet.source.clone()))?;
        let mut all = self.all();
        all.insert(name.to_string(), snippet);
        let text = serde_json::to_string(&all).map_err(|e| e.to_string())?;
        crate::platform::files::paths::write_private(&self.path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pw-code-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn a_running_record_reads_as_paused() {
        let store = Store::new(dir("paused"));
        let mut execution = Execution::new("return 1".into());
        store.save(&mut execution).expect("saved");
        assert_eq!(
            store.load(&execution.id).map(|e| e.status),
            Some(Status::Paused)
        );
    }

    #[test]
    fn revert_restores_and_removes() {
        let dir = dir("revert");
        let old = dir.join("old.txt");
        std::fs::write(&old, "before").expect("write");
        let new = dir.join("new.txt");
        let (keep, gone) = (Revert::capture(&old), Revert::capture(&new));
        std::fs::write(&old, "after").expect("write");
        std::fs::write(&new, "made").expect("write");
        keep.expect("captured").apply().expect("restored");
        gone.expect("captured").apply().expect("removed");
        assert_eq!(
            std::fs::read_to_string(&old).ok().as_deref(),
            Some("before")
        );
        assert!(!new.exists());
    }

    #[test]
    fn prune_keeps_the_newest_and_the_paused() {
        let store = Store::new(dir("prune"));
        let mut paused = Execution::new("p".into());
        paused.created_ms = 0;
        paused.status = Status::Paused;
        store.save(&mut paused).expect("saved");
        for i in 0..MAX_EXECUTIONS + 3 {
            let mut done = Execution::new(format!("{i}"));
            done.created_ms = 1 + i as u64;
            done.status = Status::Completed;
            store.save(&mut done).expect("saved");
        }
        store.prune();
        let left = store.list();
        assert_eq!(left.len(), MAX_EXECUTIONS);
        assert!(left.iter().any(|e| e.id == paused.id));
    }

    #[test]
    fn ids_cannot_climb_out() {
        let store = Store::new(dir("ids"));
        assert!(store.load("../x").is_none());
        assert!(store.delete("../x").is_err());
    }

    #[test]
    fn oversized_values_are_refused() {
        let big = Value::String("x".repeat(MAX_DURABLE_VALUE_BYTES + 1));
        assert!(check_size("it", &big).is_err());
        check_size("it", &Value::Null).unwrap();
    }
}
