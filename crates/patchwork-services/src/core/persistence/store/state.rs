use std::collections::HashMap;
use std::ops::Bound;
use std::sync::Arc;

use patchwork_domain::chats::Attachment;
use patchwork_domain::handoff::ChatMention;
use rusqlite::{Connection, params};

use super::super::chats::chat_state_keys;
use super::{Inner, Store, err};
use crate::core::Error;
use crate::core::gateway::Binding;

const DRAFTS_KEY: &str = "chat_drafts_text";
const MENTIONS_KEY: &str = "chat_drafts_chats";
const ATTACHMENTS_KEY: &str = "chat_drafts_attachments";
const GATEWAY_HIDDEN_KEY: &str = "gateway.hidden";
const GATEWAY_DISPATCHERS_KEY: &str = "gateway.dispatchers";
const GATEWAY_BINDINGS_KEY: &str = "gateway.bindings";

/// Lazily parsed gateway lists backed by `app_state`, invalidated on raw state writes.
#[derive(Debug, Default)]
pub(super) struct GatewayCache {
    hidden: Option<Arc<[String]>>,
    dispatchers: Option<Arc<[String]>>,
    bindings: Option<Arc<[Binding]>>,
}

impl GatewayCache {
    /// Clears any cached list matching `key`. Returns whether `key` affects desktop `ChatAppsStore`.
    fn invalidate(&mut self, key: &str) -> bool {
        match key {
            GATEWAY_HIDDEN_KEY => {
                self.hidden = None;
                false
            }
            GATEWAY_DISPATCHERS_KEY => {
                self.dispatchers = None;
                true
            }
            GATEWAY_BINDINGS_KEY => {
                self.bindings = None;
                true
            }
            _ => false,
        }
    }
}

/// Lazily parsed composer draft maps backed by `app_state`.
///
/// Any mutation of `Inner::state` for one of the draft keys clears the matching entry so
/// callers that go through `set_state` or `clear_state` directly never leave a stale cache.
#[derive(Debug, Default)]
pub(super) struct DraftCache {
    text: Option<HashMap<String, String>>,
    mentions: Option<HashMap<String, Vec<ChatMention>>>,
    attachments: Option<HashMap<String, Vec<Attachment>>>,
}

impl DraftCache {
    fn invalidate(&mut self, key: &str) {
        match key {
            DRAFTS_KEY => self.text = None,
            MENTIONS_KEY => self.mentions = None,
            ATTACHMENTS_KEY => self.attachments = None,
            _ => {}
        }
    }
}

fn parse_json<T: serde::de::DeserializeOwned + Default>(raw: Option<&String>) -> T {
    raw.and_then(|raw| serde_json::from_str(raw).ok())
        .unwrap_or_default()
}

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

fn is_board_state_key(key: &str) -> bool {
    key.starts_with("board:") || key.starts_with("worktree:")
}

fn is_worktree_state_key(key: &str) -> bool {
    key.starts_with("worktree:") || key.starts_with("worktree-failed:")
}

impl Inner {
    /// Records `key => value` in `state` and invalidates any cached parsed view of `key`.
    pub(super) fn set_state_value(&mut self, key: String, value: String) {
        self.drafts.invalidate(&key);
        if self.gateway.invalidate(&key) {
            self.chat_apps_state_version = self.chat_apps_state_version.wrapping_add(1);
        }
        if is_board_state_key(&key) {
            self.board_state_version = self.board_state_version.wrapping_add(1);
        }
        if is_worktree_state_key(&key) {
            self.worktree_state_version = self.worktree_state_version.wrapping_add(1);
        }
        self.state.insert(key, value);
    }

    /// Removes `key` from `state` and invalidates any cached parsed view of `key`.
    pub(super) fn remove_state_value(&mut self, key: &str) {
        self.drafts.invalidate(key);
        if self.gateway.invalidate(key) {
            self.chat_apps_state_version = self.chat_apps_state_version.wrapping_add(1);
        }
        if is_board_state_key(key) {
            self.board_state_version = self.board_state_version.wrapping_add(1);
        }
        if is_worktree_state_key(key) {
            self.worktree_state_version = self.worktree_state_version.wrapping_add(1);
        }
        self.state.remove(key);
    }

    fn drafts_text(&mut self) -> &HashMap<String, String> {
        let state = &self.state;
        self.drafts
            .text
            .get_or_insert_with(|| parse_json(state.get(DRAFTS_KEY)))
    }

    fn drafts_mentions(&mut self) -> &HashMap<String, Vec<ChatMention>> {
        let state = &self.state;
        self.drafts
            .mentions
            .get_or_insert_with(|| parse_json(state.get(MENTIONS_KEY)))
    }

    fn drafts_attachments(&mut self) -> &HashMap<String, Vec<Attachment>> {
        let state = &self.state;
        self.drafts
            .attachments
            .get_or_insert_with(|| parse_json(state.get(ATTACHMENTS_KEY)))
    }

    fn draft_changes(
        &mut self,
        chat_id: &str,
        kept: Option<&str>,
        mentions: &[ChatMention],
    ) -> Result<(bool, bool), Error> {
        if self.index(chat_id).is_none() {
            return Err(format!("No chat {chat_id}").into());
        }
        let text_changed = self.drafts_text().get(chat_id).map(String::as_str) != kept;
        let mentions_changed = self
            .drafts_mentions()
            .get(chat_id)
            .map_or(&[][..], Vec::as_slice)
            != mentions;
        Ok((text_changed, mentions_changed))
    }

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

    /// Every app state key and value whose key starts with `prefix`.
    pub(crate) fn state_entries(&self, prefix: &str) -> Vec<(String, String)> {
        self.lock()
            .state_under(prefix)
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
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
        self.lock()
            .set_state_value(key.to_owned(), value.to_owned());
        Ok(())
    }

    /// Stores each `(key, value)` pair in `entries` that differs from the current app state in a
    /// single SQLite transaction. Duplicate keys keep their last value.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub fn set_states(&self, entries: &[(&str, &str)]) -> Result<(), Error> {
        let mut dedup: Vec<(&str, &str)> = Vec::with_capacity(entries.len());
        for &(key, value) in entries {
            if let Some(slot) = dedup.iter_mut().find(|(k, _)| *k == key) {
                slot.1 = value;
            } else {
                dedup.push((key, value));
            }
        }
        if dedup.is_empty() {
            return Ok(());
        }
        {
            let inner = self.lock();
            if dedup
                .iter()
                .all(|(k, v)| inner.state.get(*k).map(String::as_str) == Some(*v))
            {
                return Ok(());
            }
        }
        let mut db = self.writer();
        let changed: Vec<(&str, &str)> = {
            let inner = self.lock();
            dedup
                .into_iter()
                .filter(|(k, v)| inner.state.get(*k).map(String::as_str) != Some(*v))
                .collect()
        };
        match changed.as_slice() {
            [] => return Ok(()),
            [(key, value)] => write_state(&db, key, value).map_err(err)?,
            many => {
                let tx = db.transaction().map_err(err)?;
                for &(key, value) in many {
                    write_state(&tx, key, value).map_err(err)?;
                }
                tx.commit().map_err(err)?;
            }
        }
        let mut inner = self.lock();
        for (key, value) in changed {
            inner.set_state_value(key.to_owned(), value.to_owned());
        }
        Ok(())
    }

    /// Each chat's unsent composer text, by chat id.
    pub(crate) fn chat_drafts(&self) -> HashMap<String, String> {
        self.lock().drafts_text().clone()
    }

    /// Chat `chat_id`'s unsent composer text, if it has any.
    pub(crate) fn chat_draft(&self, chat_id: &str) -> Option<String> {
        self.lock().drafts_text().get(chat_id).cloned()
    }

    /// The chats each chat's unsent composer text brings in, by chat id.
    pub(crate) fn chat_draft_mentions_all(&self) -> HashMap<String, Vec<ChatMention>> {
        self.lock().drafts_mentions().clone()
    }

    /// The chats chat `chat_id`'s unsent composer text brings in.
    pub(crate) fn chat_draft_mentions(&self, chat_id: &str) -> Vec<ChatMention> {
        self.lock()
            .drafts_mentions()
            .get(chat_id)
            .cloned()
            .unwrap_or_default()
    }

    /// Chat `chat_id`'s unsent composer text and the chats it brings in, under one lock.
    pub(crate) fn chat_draft_and_mentions(
        &self,
        chat_id: &str,
    ) -> (Option<String>, Vec<ChatMention>) {
        let mut inner = self.lock();
        let draft = inner.drafts_text().get(chat_id).cloned();
        let mentions = inner
            .drafts_mentions()
            .get(chat_id)
            .cloned()
            .unwrap_or_default();
        (draft, mentions)
    }

    /// The attachments kept on each chat's unsent composer draft, by chat id.
    pub(crate) fn chat_draft_attachments_all(&self) -> HashMap<String, Vec<Attachment>> {
        self.lock().drafts_attachments().clone()
    }

    /// Saves `attachments` for chat `chat_id`'s unsent composer draft.
    ///
    /// # Errors
    ///
    /// Returns an error when the database write fails.
    pub(crate) fn set_chat_draft_attachments(
        &self,
        chat_id: &str,
        attachments: &[Attachment],
    ) -> Result<(), Error> {
        if self
            .lock()
            .drafts_attachments()
            .get(chat_id)
            .map_or(&[][..], Vec::as_slice)
            == attachments
        {
            return Ok(());
        }
        let db = self.writer();
        let mut all = {
            let mut inner = self.lock();
            if inner
                .drafts_attachments()
                .get(chat_id)
                .map_or(&[][..], Vec::as_slice)
                == attachments
            {
                return Ok(());
            }
            inner.drafts_attachments().clone()
        };
        if attachments.is_empty() {
            all.remove(chat_id);
        } else {
            all.insert(chat_id.to_owned(), attachments.to_vec());
        }
        let raw = serde_json::to_string(&all).unwrap_or_default();
        write_state(&db, ATTACHMENTS_KEY, &raw).map_err(err)?;
        let mut inner = self.lock();
        inner.state.insert(ATTACHMENTS_KEY.to_owned(), raw);
        inner.drafts.attachments = Some(all);
        Ok(())
    }

    /// Updates chat `chat_id`'s unsent composer text and mentions in at most one transaction.
    ///
    /// Returns whether either changed. No-op calls return without taking the database writer lock.
    ///
    /// # Errors
    ///
    /// Returns an error when the chat is unknown or the database write fails.
    pub(crate) fn set_chat_draft(
        &self,
        chat_id: &str,
        kept: Option<&str>,
        mentions: &[ChatMention],
    ) -> Result<bool, Error> {
        {
            let (text_changed, mentions_changed) =
                self.lock().draft_changes(chat_id, kept, mentions)?;
            if !text_changed && !mentions_changed {
                return Ok(false);
            }
        }
        let mut db = self.writer();
        let (mut next_text, mut next_mentions) = {
            let mut inner = self.lock();
            let (text_changed, mentions_changed) = inner.draft_changes(chat_id, kept, mentions)?;
            if !text_changed && !mentions_changed {
                return Ok(false);
            }
            (
                text_changed.then(|| inner.drafts_text().clone()),
                mentions_changed.then(|| inner.drafts_mentions().clone()),
            )
        };
        let text_raw = next_text.as_mut().map(|drafts| {
            match kept {
                Some(text) => {
                    drafts.insert(chat_id.to_owned(), text.to_owned());
                }
                None => {
                    drafts.remove(chat_id);
                }
            }
            serde_json::to_string(drafts).unwrap_or_default()
        });
        let mentions_raw = next_mentions.as_mut().map(|all| {
            if mentions.is_empty() {
                all.remove(chat_id);
            } else {
                all.insert(chat_id.to_owned(), mentions.to_vec());
            }
            serde_json::to_string(all).unwrap_or_default()
        });
        match (&text_raw, &mentions_raw) {
            (Some(text_raw), Some(mentions_raw)) => {
                let tx = db.transaction().map_err(err)?;
                write_state(&tx, DRAFTS_KEY, text_raw).map_err(err)?;
                write_state(&tx, MENTIONS_KEY, mentions_raw).map_err(err)?;
                tx.commit().map_err(err)?;
            }
            (Some(text_raw), None) => {
                write_state(&db, DRAFTS_KEY, text_raw).map_err(err)?;
            }
            (None, Some(mentions_raw)) => {
                write_state(&db, MENTIONS_KEY, mentions_raw).map_err(err)?;
            }
            (None, None) => return Ok(false),
        }
        let mut inner = self.lock();
        if let (Some(drafts), Some(raw)) = (next_text, text_raw) {
            inner.state.insert(DRAFTS_KEY.to_owned(), raw);
            inner.drafts.text = Some(drafts);
        }
        if let (Some(all), Some(raw)) = (next_mentions, mentions_raw) {
            inner.state.insert(MENTIONS_KEY.to_owned(), raw);
            inner.drafts.mentions = Some(all);
        }
        Ok(true)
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
            self.lock().remove_state_value(key);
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
        let mut inner = self.lock();
        inner.forget_chat_writes(id);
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
        inner.forget_chat_writes(id);
        inner.chats.retain(|t| t.id != id);
        for key in &keys {
            inner.remove_state_value(key);
        }
        Ok(())
    }

    /// Deletes a project's tasks and folders.
    pub(crate) fn delete_project_chats(&self, project_id: &str) -> Result<(), Error> {
        let mut db = self.writer();
        let (chat_ids, keys): (Vec<String>, Vec<String>) = {
            let inner = self.lock();
            let mut chat_ids = Vec::new();
            let mut keys = Vec::new();
            for t in inner
                .chats
                .iter()
                .filter(|t| t.project_id.as_deref() == Some(project_id))
            {
                chat_ids.push(t.id.clone());
                keys.extend(chat_state_keys(&t.id));
            }
            (chat_ids, keys)
        };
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
        for chat_id in &chat_ids {
            inner.forget_chat_writes(chat_id);
        }
        for key in &keys {
            inner.remove_state_value(key);
        }
        inner
            .chats
            .retain(|t| t.project_id.as_deref() != Some(project_id));
        let before_folders = inner.folders.len();
        inner.folders.retain(|f| f.project_id != project_id);
        if inner.folders.len() != before_folders {
            inner.folders_version = inner.folders_version.wrapping_add(1);
        }
        Ok(())
    }

    /// Cached `"gateway.hidden"` ids parsed once until mutated.
    #[must_use]
    pub fn gateway_hidden(&self) -> Arc<[String]> {
        let mut inner = self.lock();
        let Inner { state, gateway, .. } = &mut *inner;
        Arc::clone(gateway.hidden.get_or_insert_with(|| {
            Arc::from(parse_json::<Vec<String>>(state.get(GATEWAY_HIDDEN_KEY)))
        }))
    }

    /// Cached `"gateway.dispatchers"` ids parsed once until mutated.
    #[must_use]
    pub fn gateway_dispatchers(&self) -> Arc<[String]> {
        let mut inner = self.lock();
        let Inner { state, gateway, .. } = &mut *inner;
        Arc::clone(gateway.dispatchers.get_or_insert_with(|| {
            Arc::from(parse_json::<Vec<String>>(
                state.get(GATEWAY_DISPATCHERS_KEY),
            ))
        }))
    }

    /// Cached `"gateway.bindings"` list parsed once until mutated.
    #[must_use]
    pub fn gateway_bindings(&self) -> Arc<[Binding]> {
        let mut inner = self.lock();
        let Inner { state, gateway, .. } = &mut *inner;
        Arc::clone(gateway.bindings.get_or_insert_with(|| {
            Arc::from(parse_json::<Vec<Binding>>(state.get(GATEWAY_BINDINGS_KEY)))
        }))
    }

    /// Monotonic version of the in-memory folders list.
    #[must_use]
    pub fn folders_version(&self) -> u64 {
        self.lock().folders_version
    }

    /// Monotonic version of persisted gateway bindings and dispatchers.
    #[must_use]
    pub fn chat_apps_state_version(&self) -> u64 {
        self.lock().chat_apps_state_version
    }

    /// Monotonic version of persisted task board and worktree state.
    #[must_use]
    pub fn board_state_version(&self) -> u64 {
        self.lock().board_state_version
    }

    /// Monotonic version of persisted `worktree:` and `worktree-failed:` state.
    #[must_use]
    pub fn worktree_state_version(&self) -> u64 {
        self.lock().worktree_state_version
    }
}
