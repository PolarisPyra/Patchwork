use crate::core::Error;
use std::path::Path;
use rusqlite::{Connection, OpenFlags};
use super::{err, DB_FILE, Store};

impl Store {
    /// Copies the database in the folder `from` to the folder `to`, as one snapshot even while
    /// another Patchwork has it open. The copy's scheduled tasks and chat apps are turned off, so
    /// they do not also run from it. Does nothing when `to` has a database or `from` has none; true
    /// when it copied.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot be read or the copy written.
    pub fn copy(from: &Path, to: &Path) -> Result<bool, Error> {
        let (source, target) = (from.join(DB_FILE), to.join(DB_FILE));
        if target.exists() || !source.is_file() {
            return Ok(false);
        }
        std::fs::create_dir_all(to).map_err(err)?;
        Connection::open_with_flags(&source, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|conn| conn.execute("VACUUM INTO ?1", [target.to_string_lossy()]))
            .map_err(err)?;
        // The copy runs no scheduled tasks and answers no chat apps: the released app does both.
        Connection::open(&target)
            .and_then(|conn| {
                conn.execute("UPDATE scheduled_tasks SET enabled = 0", [])?;
                // The released app's secrets stay its own: the copy gets a vault of its own,
                // without the chat app tokens. A database from before the vault has no tables.
                let sealed: bool = conn.query_row(
                    "SELECT count(*) = 2 FROM sqlite_master \
                     WHERE type = 'table' AND name IN ('secrets', 'vault')",
                    [],
                    |r| r.get(0),
                )?;
                if sealed {
                    conn.execute_batch("DELETE FROM secrets; DELETE FROM vault;")?;
                    // A terminal variable's value was in the vault, so only the removals stay.
                    conn.execute(
                        "UPDATE settings SET json = json_set(json, '$.terminal.env', json((\
                         SELECT json_group_object(key, json('null')) \
                         FROM json_each(settings.json, '$.terminal.env') WHERE type = 'null'))) \
                         WHERE json_type(json, '$.terminal.env') = 'object'",
                        [],
                    )?;
                }
                conn.execute(
                    "UPDATE settings SET json = json_set(json, '$.gateway.platforms', json((\
                     SELECT json_group_object(key, json_set(value, '$.enabled', json('false'))) \
                     FROM json_each(settings.json, '$.gateway.platforms')))) \
                     WHERE json_type(json, '$.gateway.platforms') = 'object'",
                    [],
                )
            })
            .map_err(err)?;
        Ok(true)
    }
}
