use crate::core::Error;
use rusqlite::{params, OptionalExtension};
use super::super::chats::chat_state_keys;
use super::{err, Store};

impl Store {
    pub(crate) fn saved_prompts(&self) -> Result<Vec<String>, Error> {
        let store = self.lock();
        let mut query = store.conn.prepare(
            "SELECT value FROM app_state WHERE key GLOB 'prompt-library/*' ORDER BY value COLLATE NOCASE"
        ).map_err(err)?;
        query
            .query_map([], |row| row.get(0))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(|error| err(error).into())
    }

    /// A value from the `app_state` table, if one was stored.
    pub fn state(&self, key: &str) -> Option<String> {
        self.lock()
            .conn
            .query_row("SELECT value FROM app_state WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .unwrap_or_else(|e| {
                log::warn!(key:% = key, error:% = e; "could not read the app state {{key}}: {{error}}");
                None
            })
    }

    /// Stores `value` under `key` in the app state.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_state(&self, key: &str, value: &str) -> Result<(), Error> {
        self.lock()
            .conn
            .execute(
                "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(err)?;
        Ok(())
    }

    /// Changes the value under `key` with `f`, which gets the value kept now and returns the one
    /// to keep, or None to leave it. No other change to the app state comes between.
    ///
    /// # Errors
    ///
    /// Returns an error when the database read or write fails.
    pub(crate) fn update_state(
        &self,
        key: &str,
        f: impl FnOnce(Option<String>) -> Option<String>,
    ) -> Result<(), Error> {
        let store = self.lock();
        let now = store
            .conn
            .query_row("SELECT value FROM app_state WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()
            .map_err(err)?;
        if let Some(value) = f(now) {
            store
                .conn
                .execute(
                    "INSERT INTO app_state (key, value) VALUES (?1, ?2)
                     ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )
                .map_err(err)?;
        }
        Ok(())
    }

    /// The keys in the app state that start with `prefix`.
    pub(crate) fn state_keys(&self, prefix: &str) -> Vec<String> {
        let store = self.lock();
        let keys = store
            .conn
            .prepare("SELECT key FROM app_state WHERE substr(key, 1, length(?1)) = ?1")
            .and_then(|mut query| {
                query
                    .query_map([prefix], |r| r.get(0))?
                    .collect::<Result<Vec<String>, _>>()
            });
        keys.unwrap_or_else(|e| {
            log::warn!(prefix:% = prefix, error:% = e; "could not list the app state under {{prefix}}: {{error}}");
            Vec::new()
        })
    }

    /// Forgets a stored value, so `state` answers None for it again.
    pub(crate) fn clear_state(&self, key: &str) -> Result<(), Error> {
        self.lock()
            .conn
            .execute("DELETE FROM app_state WHERE key = ?1", [key])
            .map_err(err)?;
        Ok(())
    }

    /// Deletes a chat's messages and its agent session, so its next turn starts a new
    /// conversation. The chat itself stays.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot delete the chat's messages or reset its session
    /// and goal.
    pub fn clear_chat(&self, id: &str) -> Result<(), Error> {
        let mut inner = self.lock();
        let tx = inner.conn.transaction().map_err(err)?;
        tx.execute("DELETE FROM messages WHERE chat_id = ?1", [id])
            .map_err(err)?;
        tx.execute(
            "UPDATE chats SET session_id = NULL, goal = NULL WHERE id = ?1",
            [id],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        if let Some(t) = inner.chats.iter_mut().find(|t| t.id == id) {
            // With no messages left, the chat is whole as it is, and a read under way is stale.
            t.install(Vec::new());
            t.session_id = None;
            t.goal = None;
        }
        Ok(())
    }

    /// Deletes the chat and everything stored for it.
    ///
    /// # Errors
    ///
    /// Returns an error when the database cannot delete the chat or its saved state.
    pub fn delete_chat(&self, id: &str) -> Result<(), Error> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        // All of it or none: a chat row gone with its state left would come back empty.
        let tx = inner.conn.transaction().map_err(err)?;
        tx.execute("DELETE FROM chats WHERE id = ?1", [id])
            .map_err(err)?;
        for key in chat_state_keys(id) {
            tx.execute("DELETE FROM app_state WHERE key = ?1", [key])
                .map_err(err)?;
        }
        tx.commit().map_err(err)?;
        inner.chats.retain(|t| t.id != id);
        Ok(())
    }

    /// Deletes a project's tasks and folders.
    pub(crate) fn delete_project_chats(&self, project_id: &str) -> Result<(), Error> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        let tx = inner.conn.transaction().map_err(err)?;
        tx.execute("DELETE FROM chats WHERE project_id = ?1", [project_id])
            .map_err(err)?;
        let ids: Vec<String> = inner
            .chats
            .iter()
            .filter(|t| t.project_id.as_deref() == Some(project_id))
            .map(|t| t.id.clone())
            .collect();
        for key in ids.iter().flat_map(|id| chat_state_keys(id)) {
            tx.execute("DELETE FROM app_state WHERE key = ?1", [key])
                .map_err(err)?;
        }
        tx.execute("DELETE FROM folders WHERE project_id = ?1", [project_id])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        inner
            .chats
            .retain(|t| t.project_id.as_deref() != Some(project_id));
        inner.folders.retain(|f| f.project_id != project_id);
        Ok(())
    }
}
