//! The `settings` and `projects` tables.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::Value;

use crate::core::projects::Project;
use crate::core::settings::Settings;

/// Last settings JSON value and project list known to match what is stored in SQLite.
#[derive(Debug, Default)]
pub(super) struct PersistedSettings {
    pub(super) settings: Option<Value>,
    pub(super) projects: Option<Vec<Project>>,
}

/// Serializes the non-project part of `settings` into a JSON value for key-order-independent diffing.
pub(super) fn settings_value(settings: &Settings) -> Option<Value> {
    let rest = Settings {
        projects: vec![],
        ..settings.clone()
    };
    serde_json::to_value(&rest).ok()
}

/// Writes only the changed parts (`settings` JSON row and/or `projects` table) within `tx`.
pub(super) fn save_settings_parts(
    tx: &Transaction,
    settings_json: Option<&str>,
    projects: Option<&[Project]>,
) -> rusqlite::Result<()> {
    if let Some(text) = settings_json {
        tx.execute(
            "INSERT INTO settings (id, json) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET json = excluded.json",
            [text],
        )?;
    }
    if let Some(projects) = projects {
        tx.execute("DELETE FROM projects", [])?;
        for (i, p) in projects.iter().enumerate() {
            let archived_at = p.archived_at.and_then(|ts| i64::try_from(ts).ok());
            tx.execute(
                "INSERT INTO projects (id, name, path, position, pinned, archived_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![p.id, p.name, p.path, i, i32::from(p.pinned), archived_at],
            )?;
        }
    }
    Ok(())
}

pub(super) fn load_settings(conn: &Connection) -> rusqlite::Result<(Settings, PersistedSettings)> {
    let stored: Option<String> = conn
        .query_row("SELECT json FROM settings WHERE id = 1", [], |r| r.get(0))
        .optional()?;
    let mut stored_value = None;
    let mut settings: Settings = match stored {
        None => Settings::default(),
        Some(text) => match serde_json::from_str(&text) {
            Ok(settings) => {
                stored_value = serde_json::from_str::<Value>(&text).ok();
                settings
            }
            // Kept apart, so saving the defaults cannot lose what the settings held.
            Err(e) => {
                log::warn!(
                    error:% = e;
                    "the saved settings are not valid JSON ({{error}}); starting from defaults"
                );
                conn.execute(
                    "INSERT INTO app_state (key, value) VALUES ('unreadable_settings', ?1)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    [&text],
                )?;
                Settings::default()
            }
        },
    };
    settings.upgrade();
    let persisted_json = match (stored_value, settings_value(&settings)) {
        (Some(stored_v), Some(current_v)) if stored_v == current_v => Some(current_v),
        _ => None,
    };
    // Folders added on Windows before paths were kept plain carry the `\\?\` prefix.
    let mut stmt =
        conn.prepare("SELECT id, name, path, pinned, archived_at FROM projects ORDER BY position")?;
    let mut normalized = false;
    settings.projects = stmt
        .query_map([], |r| {
            let raw_path: String = r.get(2)?;
            let path = plain_path(raw_path.clone());
            if path != raw_path {
                normalized = true;
            }
            let pinned: i64 = r.get(3)?;
            let archived_at: Option<i64> = r.get(4)?;
            Ok(Project {
                id: r.get(0)?,
                name: r.get(1)?,
                path,
                pinned: pinned != 0,
                archived_at: archived_at.and_then(|ts| u64::try_from(ts).ok()),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let persisted = PersistedSettings {
        settings: persisted_json,
        projects: (!normalized).then(|| settings.projects.clone()),
    };
    Ok((settings, persisted))
}

/// `path` without the `\\?\` prefix a Windows path kept by an earlier version may carry.
fn plain_path(path: String) -> String {
    crate::core::system::files::paths::without_verbatim(std::path::Path::new(&path)).unwrap_or(path)
}
