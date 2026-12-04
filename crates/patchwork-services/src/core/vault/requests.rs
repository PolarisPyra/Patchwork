//! Secrets an agent asks the user for.
//!
//! The agent calls [`TOOL`], a private card in the chat takes the value, and the agent is told only
//! the path of an owner-only file holding it, which it reads inside the command that needs it. The
//! value never enters the chat, the logs or the model's context. Each file is deleted a day after
//! it was written.

// Rust guideline compliant 2026-10-09

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::core::Core;
pub use crate::harness::own_tools::secret::{DESCRIPTION, TOOL, input_schema};

pub use patchwork_model::secrets::{Secret, SecretStatus};

/// The folder in Patchwork's state folder the files are written to.
const FOLDER: &str = "secrets";
/// How long a file is kept.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// How often old files are looked for.
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);
const DEFAULT_WAIT: Duration = Duration::from_secs(10 * 60);
const MAX_WAIT: Duration = Duration::from_secs(60 * 60);

/// What the agent asked for, read from the tool's arguments.
#[derive(Debug)]
pub struct SecretAsk {
    pub label: String,
    pub reason: String,
    pub placeholder: Option<String>,
    /// How long to wait for the user.
    pub wait: Duration,
}

impl SecretAsk {
    /// Reads a secret request from the arguments of a tool call.
    ///
    /// # Errors
    ///
    /// Returns an error when the arguments give no label.
    pub fn parse(args: &Value) -> Result<Self, Error> {
        let text = |key: &str| {
            args[key]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let label = text("label").ok_or("Give the secret a label")?;
        let wait = args["timeoutMs"]
            .as_u64()
            .map_or(DEFAULT_WAIT, Duration::from_millis)
            // At least a second, so a tiny timeout from the model cannot close the request before it shows.
            .clamp(Duration::from_secs(1), MAX_WAIT);
        Ok(Self {
            label,
            reason: text("reason").unwrap_or_default(),
            placeholder: text("placeholder"),
            wait,
        })
    }
}

/// The tool's result for the agent: where the secret is, or why there is none.
#[must_use]
pub fn tool_result(status: SecretStatus, file: Option<&Path>) -> String {
    match (status, file) {
        (SecretStatus::Saved, Some(file)) => json!({
            "status": "saved",
            "file": file,
            "note": "Read the file inside the command that needs it and never print it. It is deleted after 24 hours.",
        }),
        (status, _) => json!({
            "status": status,
            "note": "No secret was saved. Ask again if it is still needed.",
        }),
    }
    .to_string()
}

/// The requests waiting for the user, by id, each with its chat and what it is answered
/// through: the file's path, or None when declined.
#[derive(Debug, Default)]
pub struct Waiters(Mutex<HashMap<String, Waiter>>);

/// A request's chat, and what it is answered through.
type Waiter = (String, Sender<Option<PathBuf>>);

impl Waiters {
    /// Waits on `id` in `chat_id`, until it is answered.
    pub(crate) fn add(&self, id: &str, chat_id: &str) -> Receiver<Option<PathBuf>> {
        let (tx, rx) = mpsc::channel();
        self.lock()
            .insert(id.to_string(), (chat_id.to_string(), tx));
        rx
    }

    /// Stops waiting on `id`; false if it was answered first.
    pub(crate) fn remove(&self, id: &str) -> bool {
        self.lock().remove(id).is_some()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Waiter>> {
        self.0.locked()
    }
}

impl Core {
    /// Answers the agent's request `request_id` in the chat: `Some` saves the value to a file
    /// only the user can read and tells the agent its path, and None declines.
    ///
    /// # Errors
    ///
    /// Returns an error when the request is no longer waiting in that chat, the value is empty,
    /// or the secret file cannot be written.
    pub fn answer_secret(
        &self,
        chat_id: &str,
        request_id: &str,
        value: Option<String>,
    ) -> Result<(), Error> {
        let gone = || "This request is no longer waiting for an answer".to_string();
        let mut waiters = self.secrets.lock();
        if waiters
            .get(request_id)
            .is_none_or(|(chat, _)| chat != chat_id)
        {
            return Err(gone().into());
        }
        let file = match value {
            Some(value) if value.is_empty() => return Err("Enter the secret first".into()),
            Some(value) => Some(store(&value)?),
            None => None,
        };
        let (_, waiter) = waiters.remove(request_id).ok_or_else(gone)?;
        drop(waiters);
        if waiter.send(file.clone()).is_err() {
            if let Some(file) = file {
                let _ = std::fs::remove_file(file);
            }
            return Err(gone().into());
        }
        Ok(())
    }
}

/// Writes `value` to a new file in a folder only the user can open, readable only by them.
fn store(value: &str) -> Result<PathBuf, Error> {
    use std::io::Write;
    let failed = |e: std::io::Error| format!("Could not save the secret: {e}");
    let dir = crate::core::system::dirs().state.join(FOLDER);
    std::fs::create_dir_all(&dir).map_err(failed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(failed)?;
    };
    let path = dir.join(crate::core::system::new_id());
    let partial = path.with_extension("partial");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&partial).and_then(|mut file| {
        file.write_all(value.as_bytes())?;
        file.sync_all()
    });
    if let Err(e) = written.and_then(|()| std::fs::rename(&partial, &path)) {
        let _ = std::fs::remove_file(&partial);
        return Err(failed(e).into());
    }
    Ok(path)
}

/// Deletes the files written more than a day ago, now and then every hour while Patchwork runs.
pub fn keep_swept() {
    std::thread::spawn(|| {
        loop {
            sweep();
            std::thread::sleep(SWEEP_EVERY);
        }
    });
}

fn sweep() {
    let Ok(entries) = std::fs::read_dir(crate::core::system::dirs().state.join(FOLDER)) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > KEEP);
        if old && let Err(e) = std::fs::remove_file(entry.path()) {
            log::warn!(error:% = e; "could not delete an expired secret file: {{error}}");
        }
    }
}
