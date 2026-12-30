//! The database connection apart from the chats in memory: who may write it, how it is read
//! beside a write, and the thread that moves its write-ahead log into the database file.

use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::core::system::Locked;

/// The size the write-ahead log may reach before it is moved into the database file.
const LOG_KEPT: u64 = 4 << 20;

/// The size past which writers wait for the log to be moved: under writes that never pause, a
/// log moved beside them is never quite empty, and only an empty one starts over.
const LOG_MAX: u64 = 32 << 20;

/// The shortest time between two looks at the log.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// The most idle read-only connections kept ready to reuse.
const MAX_READERS: usize = 4;

/// The database: one connection for every write, and read-only connections of their own for reads
/// that should not wait on a write.
#[derive(Debug)]
pub(super) struct Database {
    path: PathBuf,
    conn: Arc<Mutex<Connection>>,
    readers: Mutex<Vec<Connection>>,
    written: SyncSender<()>,
}

/// The one connection that writes, held by whoever changes what the store keeps. The log is
/// looked at once it is let go.
#[derive(Debug)]
pub(in super::super) struct Writer<'a> {
    conn: MutexGuard<'a, Connection>,
    written: &'a SyncSender<()>,
}

/// A read-only connection checked out from the database, returned to the pool when dropped.
#[derive(Debug)]
pub(in super::super) struct Reader<'a> {
    conn: Option<Connection>,
    pool: &'a Mutex<Vec<Connection>>,
}

impl Database {
    /// Takes over `conn`, whose file is at `path`.
    pub(super) fn new(conn: Connection, path: PathBuf) -> rusqlite::Result<Self> {
        // SQLite moves the log inside whichever commit finds it long, and syncs both files while
        // it does: tens of milliseconds in which nothing else can be saved.
        conn.pragma_update(None, "wal_autocheckpoint", 0)?;
        conn.pragma_update(None, "journal_size_limit", LOG_KEPT as i64)?;
        let conn = Arc::new(Mutex::new(conn));
        let (written, woken) = sync_channel(1);
        let (file, writer) = (path.clone(), Arc::downgrade(&conn));
        let started = std::thread::Builder::new()
            .name("database-log".into())
            .spawn(move || keep_log_short(&file, &writer, &woken));
        if let Err(e) = started {
            log::warn!(error:% = e; "could not start moving the database log: {{error}}");
            conn.locked()
                .pragma_update(None, "wal_autocheckpoint", 1000)?;
        }
        Ok(Self {
            path,
            conn,
            readers: Mutex::new(Vec::new()),
            written,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn writer(&self) -> Writer<'_> {
        Writer {
            conn: self.conn.locked(),
            written: &self.written,
        }
    }

    /// A connection that only reads, and sees every write committed before its first query.
    pub(super) fn reader(&self) -> rusqlite::Result<Reader<'_>> {
        let conn = if let Some(conn) = self.readers.locked().pop() {
            conn
        } else {
            let conn = Connection::open_with_flags(&self.path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            conn.execute_batch("PRAGMA cache_size = -256;")?;
            conn
        };
        Ok(Reader {
            conn: Some(conn),
            pool: &self.readers,
        })
    }
}

impl Deref for Reader<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.conn
            .as_ref()
            .expect("reader connection held until drop")
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take()
            && conn.is_autocommit()
        {
            let mut pool = self.pool.locked();
            if pool.len() < MAX_READERS {
                pool.push(conn);
            }
        }
    }
}

impl Deref for Writer<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.conn
    }
}

impl DerefMut for Writer<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        // Full means the thread already has a look to come.
        let _ = self.written.try_send(());
    }
}

/// Moves the log of the database at `path` into it after writes that left it long, until the
/// store is gone. It runs on a connection of its own, so nobody waits for the disk meanwhile.
fn keep_log_short(path: &Path, writer: &Weak<Mutex<Connection>>, woken: &Receiver<()>) {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    let size = || std::fs::metadata(&log).map_or(0, |file| file.len());
    let conn = match Connection::open(path) {
        Ok(conn) => conn,
        Err(e) => {
            log::warn!(error:% = e; "could not open the database to move its log: {{error}}");
            return;
        }
    };
    if let Err(e) = conn.pragma_update(None, "journal_size_limit", LOG_KEPT as i64) {
        log::warn!(error:% = e; "could not set journal_size_limit on log mover: {{error}}");
    }
    if let Err(e) = conn.busy_timeout(Duration::from_secs(1)) {
        log::warn!(error:% = e; "could not set busy_timeout on log mover: {{error}}");
    }
    while woken.recv().is_ok() {
        if size() > LOG_KEPT {
            checkpoint(&conn, false);
        }
        if size() > LOG_MAX
            && let Some(writer) = writer.upgrade()
        {
            // Little is left to move by now, and TRUNCATE shrinks the WAL back to journal_size_limit.
            let _held = writer.locked();
            checkpoint(&conn, true);
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Moves the log into the database: `PASSIVE` alongside writers, or `TRUNCATE` when the writer
/// lock is held and the log grew past `LOG_MAX`.
fn checkpoint(conn: &Connection, truncate: bool) {
    let sql = if truncate {
        "PRAGMA wal_checkpoint(TRUNCATE)"
    } else {
        "PRAGMA wal_checkpoint(PASSIVE)"
    };
    match conn.query_row(sql, [], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    }) {
        Ok((busy, log, checkpointed)) if busy != 0 => {
            log::debug!(
                busy,
                log,
                checkpointed,
                truncate;
                "database WAL checkpoint finished busy (busy={busy}, log={log}, checkpointed={checkpointed}, truncate={truncate})"
            );
        }
        Ok(_) => {}
        Err(e) => {
            log::warn!(error:% = e; "could not move the database log: {{error}}");
        }
    }
}
