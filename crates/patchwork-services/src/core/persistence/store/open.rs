use crate::core::Error;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use rusqlite::{Connection, params};
use patchwork_storage::migrations;
use super::super::settings::{load_settings, save_settings_parts, settings_value};
use super::super::chats::{load_folders, load_chats, load_state, save_chat_row};
use crate::core::settings::Settings;
use crate::core::vault::VaultTimeout;
use crate::core::system::processes::instance;
use crate::core::chats::MessageStatus;
use super::db::{AUTO_VACUUM_INCREMENTAL, Database, Reader, Writer};
use super::{DraftCache, GatewayCache, Held, Inner, Store, enc, err, stop_streaming};
use crate::core::system::Locked;

/// Databases up to this size are upgraded automatically to `auto_vacuum = INCREMENTAL` on open;
/// larger databases keep startup instant and expose explicit compaction instead.
const AUTO_MIGRATE_MAX_BYTES: u64 = 64 << 20;

/// Storage usage and auto-vacuum mode of `patchwork.db`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatabaseStorageStats {
    pub file_bytes: u64,
    pub reclaimable_bytes: u64,
    pub incremental_vacuum: bool,
}

/// Before/after measurements from compacting `patchwork.db`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatabaseCompaction {
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub reclaimed_bytes: u64,
    pub enabled_incremental: bool,
}

impl Store {
    /// Opens the database in `dir`, bringing its schema up to date and loading what it holds.
    ///
    /// # Errors
    ///
    /// Returns an error when the data folder or database cannot be created, opened, or migrated,
    /// or when stored settings, chats, or folders cannot be read or updated.
    pub fn open(dir: &Path) -> Result<Self, Error> {
        std::fs::create_dir_all(dir).map_err(err)?;
        // The database holds what was said in chats, so its folder is the user's alone.
        #[cfg(unix)]
        if let Err(e) =
            std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
        {
            log::warn!(error:% = e; "could not make the data folder private: {{error}}");
        }
        let owner = claim(dir);
        let mut conn = open(dir, owner.is_some())?;
        // A reply still streaming in the database belongs to an app that is gone: it was cut
        // off, and its turn can be resumed. Beside a running Patchwork the reply may be live in
        // that one, so the database is left alone and the reply is only shown as stopped here.
        if owner.is_some() {
            conn.execute(
                "UPDATE messages SET status = ?1 WHERE id IN (SELECT id FROM live_messages) AND status = ?2",
                params![
                    enc(&MessageStatus::Interrupted),
                    enc(&MessageStatus::Streaming)
                ],
            )
            .map_err(err)?;
        }
        let (settings, persisted_settings) = load_settings(&conn).map_err(err)?;
        let mut chats = load_chats(&conn).map_err(err)?;
        if owner.is_none() {
            for chat in &mut chats {
                stop_streaming(&mut chat.messages);
            }
        }
        // A goal that was being pursued when the app quit is no longer pursued: its agent
        // process ended with the app. It is paused, so it can be resumed rather than shown as active.
        // Beside a running Patchwork the goal is that one's live work, and stays as it is.
        let tx = conn.transaction().map_err(err)?;
        let mut goals_cut_off = Vec::new();
        for t in chats.iter_mut().filter(|_| owner.is_some()) {
            if let Some(goal) = t
                .goal
                .take_if(|g| g.status == crate::core::chats::GoalStatus::Active)
            {
                let paused = crate::core::chats::GoalStatus::Paused;
                t.goal = Some(goal.with_status(paused, crate::core::system::now_ms()));
                save_chat_row(&tx, t, None).map_err(err)?;
                goals_cut_off.push(t.id.clone());
            }
        }
        tx.commit().map_err(err)?;
        let folders = load_folders(&conn).map_err(err)?;
        let scheduled_tasks = match super::super::scheduled::load(&conn) {
            Ok(tasks) => tasks,
            Err(e) => {
                // A row that cannot be read would otherwise stop every schedule without a word,
                // and the timer would look like it was working.
                log::error!(error:% = e; "scheduled tasks could not be read: {{error}}");
                Vec::new()
            }
        };
        let state = load_state(&conn).map_err(err)?;
        Ok(Self {
            inner: Mutex::new(Inner {
                settings,
                persisted_settings,
                chats: chats.into_iter().map(Held::light).collect(),
                folders,
                scheduled_tasks,
                state,
                drafts: DraftCache::default(),
                gateway: GatewayCache::default(),
                folders_version: 0,
                chat_apps_state_version: 0,
                board_state_version: 0,
                worktree_state_version: 0,
                unwritten: HashMap::new(),
                write_cost: Duration::ZERO,
                rewrites: HashMap::new(),
                shared: owner.is_none(),
            }),
            database: Database::new(conn, dir.join(DB_FILE)).map_err(err)?,
            owner,
            goals_cut_off,
        })
    }

    /// The chats whose goal was being pursued when the last session closed. Each was paused as
    /// this one opened, and goes on when its turn is resumed.
    #[must_use]
    pub fn goals_cut_off(&self) -> &[String] {
        &self.goals_cut_off
    }

    /// Whether this is the first Patchwork using the data folder. Only that one resumes the
    /// turns an earlier run left unfinished, so two apps never run the same turn.
    #[must_use]
    pub fn owns_data(&self) -> bool {
        self.owner.is_some()
    }

    /// What is in memory, for only as long as it takes to read or change: the UI thread waits
    /// on it, so no query runs while it is held.
    pub(in super::super) fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.locked()
    }

    /// The connection that writes. Taken before `lock`, never while holding it.
    pub(in super::super) fn writer(&self) -> Writer<'_> {
        self.database.writer()
    }

    /// A pooled connection that only reads, without waiting on the writer.
    pub(in super::super) fn reader(&self) -> rusqlite::Result<Reader<'_>> {
        self.database.reader()
    }

    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// Runs `f` over the settings without copying them. The store lock is held while `f` runs, so
    /// `f` takes what it needs and must not call back into [`Store`].
    pub fn with_settings<R>(&self, f: impl FnOnce(&Settings) -> R) -> R {
        f(&self.lock().settings)
    }

    /// Minutes between background update checks, without cloning the full settings.
    #[must_use]
    pub fn update_check_every_minutes(&self) -> u32 {
        self.lock().settings.updates.check_every_minutes
    }

    /// When an open vault with a password locks by itself, without cloning the full settings.
    #[must_use]
    pub fn vault_timeout(&self) -> VaultTimeout {
        self.lock().settings.vault.timeout
    }

    /// Current size, reclaimable freelist bytes, and incremental auto-vacuum status of `patchwork.db`.
    #[must_use]
    pub fn database_storage_stats(&self) -> Option<DatabaseStorageStats> {
        let file_bytes = std::fs::metadata(self.database.path()).ok()?.len();
        let conn = self.reader().ok()?;
        let page_size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0)).ok()?;
        let freelist: i64 = conn
            .query_row("PRAGMA freelist_count", [], |r| r.get(0))
            .ok()?;
        let mode: i64 = conn
            .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
            .ok()?;
        let reclaimable_bytes = u64::try_from(freelist.max(0))
            .unwrap_or(0)
            .saturating_mul(u64::try_from(page_size.max(0)).unwrap_or(0));
        Some(DatabaseStorageStats {
            file_bytes,
            reclaimable_bytes,
            incremental_vacuum: mode == AUTO_VACUUM_INCREMENTAL,
        })
    }

    /// Reclaims dead freelist pages and enables `PRAGMA auto_vacuum = INCREMENTAL` if not yet set.
    ///
    /// For existing databases still in `auto_vacuum = NONE`, this performs the one-time `VACUUM`
    /// SQLite requires to rewrite the database header into incremental mode. Databases already in
    /// incremental mode run `PRAGMA incremental_vacuum` without rewriting live pages.
    ///
    /// # Errors
    ///
    /// Returns an error if another Patchwork instance owns the data folder or SQLite cannot
    /// compact the file.
    pub fn compact_database(&self) -> Result<DatabaseCompaction, Error> {
        if !self.owns_data() {
            return Err(Error::Message(
                "Close other Patchwork windows before compacting the database.".into(),
            ));
        }
        let path = self.database.path().to_path_buf();
        let before_bytes = std::fs::metadata(&path).map_or(0, |meta| meta.len());
        self.database.clear_readers();
        let db = self.writer();
        let mode: i64 = db
            .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
            .map_err(err)?;
        let enabled_incremental = mode != AUTO_VACUUM_INCREMENTAL;
        if enabled_incremental {
            db.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;")
                .map_err(err)?;
        } else {
            db.execute_batch("PRAGMA incremental_vacuum;")
                .map_err(err)?;
        }
        let _ = db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        drop(db);
        let after_bytes = std::fs::metadata(&path).map_or(before_bytes, |meta| meta.len());
        let reclaimed_bytes = before_bytes.saturating_sub(after_bytes);
        log::info!(
            before_bytes,
            after_bytes,
            reclaimed_bytes,
            enabled_incremental;
            "compacted database ({before_bytes} -> {after_bytes} bytes, reclaimed {reclaimed_bytes})"
        );
        Ok(DatabaseCompaction {
            before_bytes,
            after_bytes,
            reclaimed_bytes,
            enabled_incremental,
        })
    }

    /// Changes the settings with `f` and saves what `stored` makes of them, returning what `f`
    /// returns. The settings in memory are the ones `f` left.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot save the settings; the settings in memory stay as
    /// they were.
    pub fn update_settings_as<R>(
        &self,
        f: impl FnOnce(&mut Settings) -> R,
        stored: impl FnOnce(&Settings) -> Settings,
    ) -> Result<R, Error> {
        let mut db = self.writer();
        let mut next = self.settings();
        let r = f(&mut next);
        // Made before the transaction: `stored` may write the database through the vault.
        let kept = stored(&next);
        let next_value = settings_value(&kept);
        let (write_settings, write_projects) = {
            let inner = self.lock();
            let settings_changed =
                next_value.is_none() || inner.persisted_settings.settings != next_value;
            let projects_changed =
                inner.persisted_settings.projects.as_deref() != Some(kept.projects.as_slice());
            (settings_changed, projects_changed)
        };
        if write_settings || write_projects {
            let encoded = write_settings.then(|| {
                next_value
                    .as_ref()
                    .and_then(|v| serde_json::to_string(v).ok())
                    .unwrap_or_else(|| {
                        let rest = Settings {
                            projects: vec![],
                            ..kept.clone()
                        };
                        super::json(&rest)
                    })
            });
            let tx = db.transaction().map_err(err)?;
            save_settings_parts(
                &tx,
                encoded.as_deref(),
                write_projects.then_some(kept.projects.as_slice()),
            )
            .map_err(err)?;
            tx.commit().map_err(err)?;
        }
        // Always update in-memory settings even on a DB no-op (e.g. vault `unseal` / `forget`).
        let mut inner = self.lock();
        if write_settings {
            inner.persisted_settings.settings = next_value;
        }
        if write_projects {
            inner.persisted_settings.projects = Some(kept.projects);
        }
        inner.settings = next;
        Ok(r)
    }
}

pub(crate) const DB_FILE: &str = "patchwork.db";

/// Takes the data folder's lock, which the system releases when this process ends, however it
/// ends. None when another Patchwork holds it, or the lock file cannot be made.
fn claim(dir: &Path) -> Option<std::fs::File> {
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(instance::LOCK_FILE))
        .ok()?;
    file.try_lock().ok()?;
    instance::owns(dir);
    Some(file)
}

/// Opens the database in `dir`, creating it if need be, with the schema up to date.
fn open(dir: &Path, owns_data: bool) -> Result<Connection, Error> {
    std::fs::create_dir_all(dir).map_err(err)?;
    let db_path = dir.join(DB_FILE);
    let mut conn = Connection::open(&db_path).map_err(err)?;
    // Brand-new databases can enable incremental auto-vacuum before creating tables with zero
    // VACUUM cost so deleted chats and messages return pages to the OS over time.
    let page_count: i64 = conn
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap_or(1);
    if page_count == 0
        && let Err(e) = conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL;")
    {
        log::warn!(error:% = e; "could not set auto_vacuum on new database: {{error}}");
    }
    // With WAL, NORMAL syncs at checkpoints instead of every commit. A commit made a 4 ms fsync,
    // while holding the writer, for each tool event of a streaming reply. The database cannot be
    // corrupted this way; a power cut or OS crash can lose only the last commits.
    conn.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
    )
    .map_err(err)?;
    // SQLite's page cache holds 2 MB by default, which reading one long chat's outputs fills and
    // the connection keeps for the app's life. The pages are in the system's file cache anyway,
    // so a smaller one costs a copy, not a disk read. Negative means KiB.
    conn.execute_batch("PRAGMA cache_size = -256;")
        .map_err(err)?;
    migrations::run(&mut conn).map_err(|e| Error::Message(e.to_string()))?;
    // Existing small databases still in NONE mode switch to INCREMENTAL once at startup; larger
    // databases avoid blocking launch and can be compacted on demand in Settings > About.
    if owns_data && page_count > 0 {
        let mode: i64 = conn
            .query_row("PRAGMA auto_vacuum", [], |r| r.get(0))
            .unwrap_or(AUTO_VACUUM_INCREMENTAL);
        let file_bytes = std::fs::metadata(&db_path).map_or(u64::MAX, |m| m.len());
        if mode == 0 && file_bytes <= AUTO_MIGRATE_MAX_BYTES {
            if let Err(e) = conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;") {
                log::warn!(error:% = e; "could not migrate database to incremental auto_vacuum: {{error}}");
            } else {
                log::info!(file_bytes; "migrated database to incremental auto_vacuum");
            }
        }
    }
    Ok(conn)
}
