use patchwork_storage::migrations;
use rusqlite::Connection;

#[test]
fn fresh_database_migrates_once_and_rejects_unknown_history()
-> Result<(), Box<dyn std::error::Error>> {
    let mut db = Connection::open_in_memory()?;
    migrations::run(&mut db)?;
    let version: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let count: u32 = db.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
        row.get(0)
    })?;
    assert!(version > 0);
    assert_eq!(count, version);
    migrations::run(&mut db)?;
    db.execute(
        "INSERT INTO schema_migrations (id, name, applied_at) VALUES (?1, 'unknown', 0)",
        [version + 1],
    )?;
    assert!(migrations::run(&mut db).is_err());
    let after: u32 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    assert_eq!(after, version);
    Ok(())
}
