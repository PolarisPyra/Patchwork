//! The `scheduled_tasks` table: a prompt, its schedule, and when it last and next runs; and
//! `scheduled_task_runs`, the newest few runs of each.

use crate::core::Error;
use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};

use super::{dec, enc, err, json};
use super::store::Store;
use crate::core::provider::AgentKind;
use crate::core::scheduled::{RunOutcome, Schedule, Run, Task};
use crate::core::system::now_ms;
use crate::core::chats::AccessMode;

/// How many runs each task keeps.
const RECENT_RUNS: usize = 5;

/// Inserts `run` into `runs`, matching `ORDER BY started_at DESC, id DESC LIMIT RECENT_RUNS`.
/// The new run has the highest `id`, so it goes before any existing run with `r.at <= run.at`.
fn push_recent_run(runs: &mut Vec<Run>, run: Run) {
    let pos = runs.partition_point(|r| r.at > run.at);
    runs.insert(pos, run);
    runs.truncate(RECENT_RUNS);
}

struct Row {
    id: String,
    name: String,
    prompt: String,
    schedule: String,
    project_id: Option<String>,
    agent: AgentKind,
    model: Option<String>,
    access_mode: AccessMode,
    enabled: bool,
    last_run_at: Option<i64>,
    next_run_at: Option<i64>,
    created_at: i64,
    run_on: Option<String>,
}

pub(super) fn load(conn: &Connection) -> Result<Vec<Task>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, prompt, schedule, project_id, agent, model, access_mode, enabled,
                    last_run_at, next_run_at, created_at, run_on
             FROM scheduled_tasks ORDER BY created_at",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([], |row| {
            Ok(Row {
                id: row.get(0)?,
                name: row.get(1)?,
                prompt: row.get(2)?,
                schedule: row.get(3)?,
                project_id: row.get(4)?,
                agent: dec(row.get::<_, String>(5)?)?,
                model: row.get(6)?,
                access_mode: dec(row.get::<_, String>(7)?)?,
                enabled: row.get::<_, i64>(8)? != 0,
                last_run_at: row.get(9)?,
                next_run_at: row.get(10)?,
                created_at: row.get(11)?,
                run_on: row.get(12)?,
            })
        })
        .map_err(err)?;
    let rows = rows.collect::<Result<Vec<_>, _>>().map_err(err)?;
    let mut runs = recent_runs(conn)?;
    rows.into_iter()
        .map(|row| {
            let schedule: Schedule = serde_json::from_str(&row.schedule)
                .map_err(|e| format!("Database error: scheduled task {}: {e}", row.id))?;
            // A trigger that cannot be read leaves the task on its schedule.
            let trigger = row
                .run_on
                .as_deref()
                .and_then(|t| serde_json::from_str(t).ok())
                .unwrap_or_default();
            let recent_runs = runs.remove(&row.id).unwrap_or_default();
            Ok(Task {
                id: row.id,
                name: row.name,
                prompt: row.prompt,
                schedule,
                project_id: row.project_id,
                agent: row.agent,
                model: row.model,
                access_mode: row.access_mode,
                enabled: row.enabled,
                last_run_at: row.last_run_at,
                next_run_at: row.next_run_at,
                created_at: row.created_at,
                recent_runs,
                trigger,
            })
        })
        .collect()
}

/// The newest runs of every task, newest first, by task id, in one query.
fn recent_runs(conn: &Connection) -> Result<HashMap<String, Vec<Run>>, Error> {
    let mut stmt = conn
        .prepare(
            "SELECT task_id, started_at, chat_id, outcome, detail FROM (
                 SELECT *, ROW_NUMBER() OVER (
                     PARTITION BY task_id ORDER BY started_at DESC, id DESC
                 ) AS n
                 FROM scheduled_task_runs
             )
             WHERE n <= ?1
             ORDER BY task_id, started_at DESC, id DESC",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([RECENT_RUNS as i64], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Run {
                    at: row.get(1)?,
                    chat_id: row.get(2)?,
                    outcome: dec(row.get::<_, String>(3)?)?,
                    detail: row.get(4)?,
                },
            ))
        })
        .map_err(err)?;
    let mut runs: HashMap<String, Vec<Run>> = HashMap::new();
    for row in rows {
        let (task_id, run) = row.map_err(err)?;
        runs.entry(task_id).or_default().push(run);
    }
    Ok(runs)
}

/// Adds a run to a task's history and drops all but its newest few.
fn record_run(conn: &Connection, task_id: &str, run: &Run) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO scheduled_task_runs (task_id, started_at, chat_id, outcome, detail)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        params![task_id, run.at, run.chat_id, enc(&run.outcome), run.detail],
    )
    .map_err(err)?;
    conn.execute(
        "DELETE FROM scheduled_task_runs WHERE task_id = ?1 AND id NOT IN (
                 SELECT id FROM scheduled_task_runs WHERE task_id = ?1
                 ORDER BY started_at DESC, id DESC LIMIT ?2
             )",
        params![task_id, RECENT_RUNS as i64],
    )
    .map_err(err)?;
    Ok(())
}

fn save(conn: &Connection, task: &Task) -> Result<(), Error> {
    conn.execute(
        "INSERT INTO scheduled_tasks
                 (id, name, prompt, schedule, project_id, agent, model, access_mode, enabled,
                  last_run_at, next_run_at, created_at, run_on)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT (id) DO UPDATE SET name = excluded.name, prompt = excluded.prompt,
                 schedule = excluded.schedule, project_id = excluded.project_id,
                 agent = excluded.agent, model = excluded.model,
                 access_mode = excluded.access_mode, enabled = excluded.enabled,
                 last_run_at = excluded.last_run_at, next_run_at = excluded.next_run_at,
                 run_on = excluded.run_on",
        params![
            task.id,
            task.name,
            task.prompt,
            json(&task.schedule),
            task.project_id,
            enc(&task.agent),
            task.model,
            enc(&task.access_mode),
            i64::from(task.enabled),
            task.last_run_at,
            task.next_run_at,
            task.created_at,
            json(&task.trigger),
        ],
    )
    .map_err(err)?;
    Ok(())
}

impl Store {
    pub fn scheduled_tasks(&self) -> Vec<Task> {
        self.lock().scheduled_tasks.clone()
    }

    /// Adds a task, or replaces the one with its id.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn save_scheduled_task(&self, task: &Task) -> Result<(), Error> {
        let db = self.writer();
        save(&db, task)?;
        let mut inner = self.lock();
        if let Some(existing) = inner.scheduled_tasks.iter_mut().find(|t| t.id == task.id) {
            // `ON CONFLICT DO UPDATE` preserves `created_at` and does not touch
            // `scheduled_task_runs`.
            let created_at = existing.created_at;
            let recent_runs = std::mem::take(&mut existing.recent_runs);
            *existing = Task {
                created_at,
                recent_runs,
                ..task.clone()
            };
        } else {
            let saved = Task {
                recent_runs: Vec::new(),
                ..task.clone()
            };
            let pos = inner
                .scheduled_tasks
                .partition_point(|t| t.created_at <= saved.created_at);
            inner.scheduled_tasks.insert(pos, saved);
        }
        Ok(())
    }

    /// Deletes the scheduled task `id` and its runs.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot delete the task or its runs.
    pub fn remove_scheduled_task(&self, id: &str) -> Result<(), Error> {
        let mut db = self.writer();
        let tx = db.transaction().map_err(err)?;
        tx.execute("DELETE FROM scheduled_tasks WHERE id = ?1", [id])
            .map_err(err)?;
        tx.execute("DELETE FROM scheduled_task_runs WHERE task_id = ?1", [id])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        self.lock().scheduled_tasks.retain(|t| t.id != id);
        Ok(())
    }

    /// Records that a task was started at `at`, and will next start at `next`. `started` is the
    /// chat it started, or why it did not start one.
    pub(crate) fn scheduled_task_ran(
        &self,
        id: &str,
        at: i64,
        next: Option<i64>,
        started: Result<&str, &str>,
    ) -> Result<(), Error> {
        let mut db = self.writer();
        let run = match started {
            Ok(chat_id) => Run {
                at,
                chat_id: Some(chat_id.to_string()),
                outcome: RunOutcome::Started,
                detail: None,
            },
            Err(why) => Run {
                at,
                chat_id: None,
                outcome: RunOutcome::Failed,
                detail: Some(why.to_string()),
            },
        };
        let tx = db.transaction().map_err(err)?;
        let changed = tx
            .execute(
                "UPDATE scheduled_tasks SET last_run_at = ?2, next_run_at = ?3 WHERE id = ?1",
                params![id, at, next],
            )
            .map_err(err)?;
        if changed == 0 {
            return Err("The scheduled task no longer exists".into());
        }
        record_run(&tx, id, &run)?;
        tx.commit().map_err(err)?;
        if let Some(task) = self.lock().scheduled_tasks.iter_mut().find(|t| t.id == id) {
            task.last_run_at = Some(at);
            task.next_run_at = next;
            push_recent_run(&mut task.recent_runs, run);
        }
        Ok(())
    }

    /// Records that a task's slot went by too long ago to run late, and moves it on to `next`.
    /// The skipped run is dated by the slot it missed, and `detail` says why it was skipped.
    pub(crate) fn scheduled_task_skipped(
        &self,
        id: &str,
        next: Option<i64>,
        detail: String,
    ) -> Result<(), Error> {
        let mut db = self.writer();
        let tx = db.transaction().map_err(err)?;
        let missed: Option<i64> = tx
            .query_row(
                "SELECT next_run_at FROM scheduled_tasks WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(err)?
            .ok_or("The scheduled task no longer exists")?;
        tx.execute(
            "UPDATE scheduled_tasks SET next_run_at = ?2 WHERE id = ?1",
            params![id, next],
        )
        .map_err(err)?;
        let run = Run {
            at: missed.unwrap_or_else(|| now_ms() as i64),
            chat_id: None,
            outcome: RunOutcome::Skipped,
            detail: Some(detail),
        };
        record_run(&tx, id, &run)?;
        tx.commit().map_err(err)?;
        if let Some(task) = self.lock().scheduled_tasks.iter_mut().find(|t| t.id == id) {
            task.next_run_at = next;
            push_recent_run(&mut task.recent_runs, run);
        }
        Ok(())
    }
}
