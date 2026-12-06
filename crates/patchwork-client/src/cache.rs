//! What a device keeps on disk of each Patchwork it pairs with: the chats, the projects and the
//! newest messages of the chats opened lately, so the app shows them before it connects.

// Rust guideline compliant 2026-10-09

use std::path::Path;

use patchwork_protocol::app::ProjectInfo;
use patchwork_protocol::chats::Chat;
use patchwork_protocol::messages::Message;
use rusqlite::{Connection, OptionalExtension as _, params};

/// How many of a chat's newest messages are kept.
pub const KEPT_MESSAGES: usize = 40;

/// How many chats keep their messages.
const KEPT_CHATS: usize = 24;

/// The tables, made when the file is new.
const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS lists (
        pairing TEXT NOT NULL,
        kind TEXT NOT NULL,
        body TEXT NOT NULL,
        PRIMARY KEY (pairing, kind)
    );
    CREATE TABLE IF NOT EXISTS messages (
        pairing TEXT NOT NULL,
        chat_id TEXT NOT NULL,
        at INTEGER NOT NULL,
        body TEXT NOT NULL,
        PRIMARY KEY (pairing, chat_id)
    );
";

/// The `lists` row that holds the chats.
const CHATS: &str = "chats";

/// The `lists` row that holds the projects.
const PROJECTS: &str = "projects";

/// Why the cache could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// The database refused.
    #[error("cache database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// What was kept does not read back.
    #[error("cache contents: {0}")]
    Json(#[from] serde_json::Error),
}

/// What was kept of one Patchwork.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cached {
    /// Every chat, in the Patchwork's order.
    pub chats: Vec<Chat>,
    /// Every project, in sidebar order; `None` when none were kept.
    pub projects: Option<Vec<ProjectInfo>>,
    /// The chats opened lately, newest first, each with its newest messages, oldest first.
    pub messages: Vec<(String, Vec<Message>)>,
}

/// A cache file, which keeps each Patchwork apart by its address.
#[derive(Debug)]
pub struct Cache {
    db: Connection,
}

impl Cache {
    /// Opens the cache file at `path`, making it when it is not there.
    ///
    /// # Errors
    ///
    /// Returns why the file could not be opened or its tables made.
    pub fn open(path: &Path) -> Result<Self, CacheError> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        Self::over(Connection::open(path)?)
    }

    /// A cache held in memory, gone when it is dropped.
    ///
    /// # Errors
    ///
    /// Returns why the tables could not be made.
    pub fn in_memory() -> Result<Self, CacheError> {
        Self::over(Connection::open_in_memory()?)
    }

    fn over(db: Connection) -> Result<Self, CacheError> {
        db.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        db.execute_batch(SCHEMA)?;
        Ok(Self { db })
    }

    /// What was kept of the Patchwork at `pairing`.
    ///
    /// # Errors
    ///
    /// Returns why the cache could not be read.
    pub fn read(&self, pairing: &str) -> Result<Cached, CacheError> {
        let chats = self
            .list(pairing, CHATS)?
            .map(|body| serde_json::from_str(&body))
            .transpose()?
            .unwrap_or_default();
        let projects = self
            .list(pairing, PROJECTS)?
            .map(|body| serde_json::from_str(&body))
            .transpose()?;
        let mut statement = self
            .db
            .prepare("SELECT chat_id, body FROM messages WHERE pairing = ?1 ORDER BY at DESC")?;
        let rows = statement.query_map(params![pairing], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut messages = Vec::new();
        for row in rows {
            let (chat_id, body) = row?;
            messages.push((chat_id, serde_json::from_str(&body)?));
        }
        Ok(Cached {
            chats,
            projects,
            messages,
        })
    }

    fn list(&self, pairing: &str, kind: &str) -> Result<Option<String>, CacheError> {
        Ok(self
            .db
            .query_row(
                "SELECT body FROM lists WHERE pairing = ?1 AND kind = ?2",
                params![pairing, kind],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn keep_list(&self, pairing: &str, kind: &str, body: &str) -> Result<(), CacheError> {
        self.db.execute(
            "INSERT OR REPLACE INTO lists (pairing, kind, body) VALUES (?1, ?2, ?3)",
            params![pairing, kind, body],
        )?;
        Ok(())
    }

    /// Keeps `chats` as the chat list of the Patchwork at `pairing`.
    ///
    /// # Errors
    ///
    /// Returns why the cache could not be written.
    pub fn keep_chats(&self, pairing: &str, chats: &[Chat]) -> Result<(), CacheError> {
        self.keep_list(pairing, CHATS, &serde_json::to_string(chats)?)
    }

    /// Keeps `projects` as the projects of the Patchwork at `pairing`.
    ///
    /// # Errors
    ///
    /// Returns why the cache could not be written.
    pub fn keep_projects(&self, pairing: &str, projects: &[ProjectInfo]) -> Result<(), CacheError> {
        self.keep_list(pairing, PROJECTS, &serde_json::to_string(projects)?)
    }

    /// Keeps the newest [`KEPT_MESSAGES`] of `messages`, oldest first, as chat `chat_id`'s,
    /// opened at `at`, and forgets the messages of all but the [`KEPT_CHATS`] chats opened
    /// last.
    ///
    /// # Errors
    ///
    /// Returns why the cache could not be written.
    pub fn keep_messages(
        &self,
        pairing: &str,
        chat_id: &str,
        messages: &[Message],
        at: u64,
    ) -> Result<(), CacheError> {
        let newest = &messages[messages.len().saturating_sub(KEPT_MESSAGES)..];
        let at = i64::try_from(at).unwrap_or(i64::MAX);
        self.db.execute(
            "INSERT OR REPLACE INTO messages (pairing, chat_id, at, body) VALUES (?1, ?2, ?3, ?4)",
            params![pairing, chat_id, at, serde_json::to_string(newest)?],
        )?;
        self.db.execute(
            "DELETE FROM messages WHERE pairing = ?1 AND chat_id NOT IN (
                SELECT chat_id FROM messages WHERE pairing = ?1 ORDER BY at DESC LIMIT ?2
            )",
            params![pairing, i64::try_from(KEPT_CHATS).unwrap_or(i64::MAX)],
        )?;
        Ok(())
    }

    /// Forgets everything kept of the Patchwork at `pairing`.
    ///
    /// # Errors
    ///
    /// Returns why the cache could not be written.
    pub fn forget(&self, pairing: &str) -> Result<(), CacheError> {
        self.db
            .execute("DELETE FROM lists WHERE pairing = ?1", params![pairing])?;
        self.db
            .execute("DELETE FROM messages WHERE pairing = ?1", params![pairing])?;
        Ok(())
    }
}
