use std::ops::Bound;

use crate::core::Error;
use rusqlite::{Connection, params};
use super::super::chats::chat_state_keys;
use super::{Inner, Store, err};

/// Saves `value` under `key` in `app_state`, on its own or in the transaction `conn` is in.
pub(in super::super) fn write_state(
    conn: &Connection,
    key: &str,
    value: &str,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO app_state (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
    )?
    .execute(params![key, value])?;
    Ok(())
}

/// Forgets `key` in `app_state`, on its own or in the transaction `conn` is in.
pub(in super::super) fn forget_state(conn: &Connection, key: &str) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM app_state WHERE key = ?1")?
        .execute([key])?;
    Ok(())
}

impl Inner {
    /// The app state whose keys start with `prefix`.
    fn state_under<'a>(
        &'a self,
        prefix: &'a str,
    ) -> impl Iterator<Item = (&'a String, &'a String)> {
        self.state
            .range::<str, _>((Bound::Included(prefix), Bound::Unbounded))
            .take_while(move |(key, _)| key.starts_with(prefix))
    }
}

impl Store {
    /// The prompts saved in the library, by name whatever its case.
    pub(crate) fn saved_prompts(&self) -> Vec<String> {
        let mut prompts: Vec<String> = {
            let inner = self.lock();
            inner
                .state_under("prompt-library/")
                .map(|(_, value)| value.clone())
                .collect()
        };
        prompts.sort_by_cached_key(|prompt| prompt.to_ascii_lowercase());
        prompts
    }

    /// A value from the app state, if one was stored.
    pub fn state(&self, key: &str) -> Option<String> {
        self.lock().state.get(key).cloned()
    }

    /// Stores `value` under `key` in the app state.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_state(&self, key: &str, value: &str) -> Result<(), Error> {
        if self.lock().state.get(key).map(String::as_str) == Some(value) {
            return Ok(());
        }
        let db = self.writer();
        if self.lock().state.get(key).map(String::as_str) == Some(value) {
            return Ok(());
        }
        write_state(&db, key, value).map_err(err)?;
        self.lock().state.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    /// Changes the value under `key` with `f`, which gets the value kept now and returns the one
    /// to keep, or None to leave it. No other change to the app state comes between.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub(crate) fn update_state(
        &self,
        key: &str,
        f: impl FnOnce(Option<String>) -> Option<String>,
    ) -> Result<(), Error> {
        let db = self.writer();
        let now = self.state(key);
        let Some(value) = f(now.clone()) else {
            return Ok(());
        };
        if now.as_ref() == Some(&value) {
            return Ok(());
        }
        write_state(&db, key, &value).map_err(err)?;
        self.lock().state.insert(key.to_owned(), value);
        Ok(())
    }

    /// The keys in the app state that start with `prefix`.
    pub(crate) fn state_keys(&self, prefix: &str) -> Vec<String> {
        self.lock()
            .state_under(prefix)
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Forgets a stored value, so `state` answers None for it again.
    pub(crate) fn clear_state(&self, key: &str) -> Result<(), Error> {
        if !self.lock().state.contains_key(key) {
            return Ok(());
        }
        let db = self.writer();
        if self.lock().state.contains_key(key) {
            forget_state(&db, key).map_err(err)?;
            self.lock().state.remove(key);
        }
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
        let mut db = self.writer();
        let tx = db.transaction().map_err(err)?;
        tx.execute("DELETE FROM messages WHERE chat_id = ?1", [id])
            .map_err(err)?;
        tx.execute(
            "UPDATE chats SET session_id = NULL, goal = NULL WHERE id = ?1",
            [id],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        if let Some(t) = self.lock().chats.iter_mut().find(|t| t.id == id) {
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
        let mut db = self.writer();
        // All of it or none: a chat row gone with its state left would come back empty.
        let tx = db.transaction().map_err(err)?;
        tx.execute("DELETE FROM chats WHERE id = ?1", [id])
            .map_err(err)?;
        let keys = chat_state_keys(id);
        for key in &keys {
            forget_state(&tx, key).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        let mut inner = self.lock();
        inner.chats.retain(|t| t.id != id);
        for key in &keys {
            inner.state.remove(key);
        }
        Ok(())
    }

    /// Deletes a project's tasks and folders.
    pub(crate) fn delete_project_chats(&self, project_id: &str) -> Result<(), Error> {
        let mut db = self.writer();
        let keys: Vec<String> = self
            .lock()
            .chats
            .iter()
            .filter(|t| t.project_id.as_deref() == Some(project_id))
            .flat_map(|t| chat_state_keys(&t.id))
            .collect();
        let tx = db.transaction().map_err(err)?;
        tx.execute("DELETE FROM chats WHERE project_id = ?1", [project_id])
            .map_err(err)?;
        for key in &keys {
            forget_state(&tx, key).map_err(err)?;
        }
        tx.execute("DELETE FROM folders WHERE project_id = ?1", [project_id])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        let mut inner = self.lock();
        for key in &keys {
            inner.state.remove(key);
        }
        inner
            .chats
            .retain(|t| t.project_id.as_deref() != Some(project_id));
        inner.folders.retain(|f| f.project_id != project_id);
        Ok(())
    }
}
