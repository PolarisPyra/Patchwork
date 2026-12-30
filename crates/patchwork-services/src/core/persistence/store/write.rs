use crate::core::Error;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;
use rusqlite::params;
use super::super::chats::{
    ChatRowDiff, MessageRow, copy_outputs, load_chat, save_chat_row, save_message, write_message,
};
use crate::core::chats::{Chat, Message};
use super::state::{forget_state, write_state};
use super::{WRITE_DELAY, Held, err, Store};

/// How a single-message write updates the chat's `unread` flag in the same transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnreadChange {
    Keep,
    Mark,
    Clear,
}

/// How a single-message write updates an `app_state` entry in the same SQLite transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StateChange<'a> {
    None,
    Set(&'a str, &'a str),
    /// Clears `key` only if its stored first line matches `expected`.
    ClearIfFirstLine(&'a str, &'a str),
}

impl Store {
    /// Edit only chat fields. The closure sees no messages, and the existing
    /// transcript and its output cache stay untouched even if the write fails.
    pub(crate) fn update_chat_metadata<R>(
        &self,
        id: &str,
        edit: impl FnOnce(&mut Chat) -> R,
    ) -> Result<R, Error> {
        self.try_update_chat_metadata(id, edit)?
            .ok_or_else(|| crate::core::chats::NOT_FOUND.into())
    }

    /// Edit only chat fields (no-op if missing). The closure sees no messages, and the existing
    /// transcript and its output cache stay untouched even if the write fails.
    pub(crate) fn try_update_chat_metadata<R>(
        &self,
        id: &str,
        edit: impl FnOnce(&mut Chat) -> R,
    ) -> Result<Option<R>, Error> {
        self.change_metadata(id, &[], |chat| Ok(edit(chat)))
    }

    /// Invalidate provider-specific state in the same SQLite transaction as the
    /// corresponding session change. Reject stale writers before touching either.
    pub(crate) fn change_metadata<R>(
        &self,
        id: &str,
        forget: &[String],
        edit: impl FnOnce(&mut Chat) -> Result<R, Error>,
    ) -> Result<Option<R>, Error> {
        let mut db = self.writer();
        let (before, index, present_forget) = {
            let inner = self.lock();
            let Some(index) = inner.index(id) else {
                return Ok(None);
            };
            let present_forget: Vec<&String> = forget
                .iter()
                .filter(|key| inner.state.contains_key(key.as_str()))
                .collect();
            (
                inner.chats[index].with_messages(Vec::new()),
                index,
                present_forget,
            )
        };
        let mut next = before.clone();
        let result = edit(&mut next)?;
        if next.id != id || !next.messages.is_empty() {
            return Err("A metadata update cannot replace the chat or its messages".into());
        }
        let diff = ChatRowDiff::between(&before, &next);
        if !diff.any_metadata() && present_forget.is_empty() {
            return Ok(Some(result));
        }
        if diff.any_persisted() || !present_forget.is_empty() {
            let tx = db.transaction().map_err(err)?;
            save_chat_row(&tx, &next, Some(&before)).map_err(err)?;
            for key in &present_forget {
                forget_state(&tx, key).map_err(err)?;
            }
            tx.commit().map_err(err)?;
        }
        let mut inner = self.lock();
        for key in present_forget {
            inner.remove_state_value(key);
        }
        let held = &mut inner.chats[index];
        next.messages = std::mem::take(&mut held.chat.messages);
        held.chat = next;
        held.summary.take();
        Ok(Some(result))
    }

    pub(crate) fn insert_chats(&self, chats: Vec<Chat>) -> Result<(), Error> {
        self.insert(chats, &[])
    }

    /// Adds `chat`, whose messages are copies of others, as `(original id, copy id)` in
    /// `copies`: each copy gets its original's saved tool outputs, which it may hold only part
    /// of.
    pub(crate) fn insert_copy(&self, chat: Chat, copies: &[(String, String)]) -> Result<(), Error> {
        self.insert(vec![chat], copies)
    }

    fn insert(&self, chats: Vec<Chat>, copies: &[(String, String)]) -> Result<(), Error> {
        let mut db = self.writer();
        let tx = db.transaction().map_err(err)?;
        for t in &chats {
            save_chat_row(&tx, t, None).map_err(err)?;
            for (i, m) in t.messages.iter().enumerate() {
                save_message(&tx, &t.id, i, m).map_err(err)?;
            }
        }
        copy_outputs(&tx, copies).map_err(err)?;
        tx.commit().map_err(err)?;
        self.lock().chats.extend(chats.into_iter().map(Held::new));
        Ok(())
    }

    /// Atomically remember the goal's dismissal and clear it from storage and memory.
    pub(crate) fn dismiss_goal(&self, id: &str, signature: &str) -> Result<(), Error> {
        self.dismiss_goal_matching(id, signature, None).map(|_| ())
    }

    pub(crate) fn dismiss_goal_matching(
        &self,
        id: &str,
        signature: &str,
        expected: Option<&crate::core::chats::Goal>,
    ) -> Result<bool, Error> {
        self.dismiss_goal_matching_review(id, signature, expected, None)
    }

    pub(crate) fn dismiss_goal_matching_review(
        &self,
        id: &str,
        signature: &str,
        expected: Option<&crate::core::chats::Goal>,
        last_user: Option<&Option<String>>,
    ) -> Result<bool, Error> {
        let mut db = self.writer();
        let index = {
            let inner = self.lock();
            let index = inner.index(id).ok_or(crate::core::chats::NOT_FOUND)?;
            let chat = &inner.chats[index];
            if expected.is_some_and(|goal| chat.goal.as_ref() != Some(goal)) {
                return Ok(false);
            }
            if last_user.is_some_and(|last| {
                crate::core::orchestration::goal::last_user_message(chat) != *last
            }) {
                return Ok(false);
            }
            index
        };
        let key = format!("dismissed-goal:{id}");
        let tx = db.transaction().map_err(err)?;
        write_state(&tx, &key, signature).map_err(err)?;
        tx.execute("UPDATE chats SET goal = NULL WHERE id = ?1", [id])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        let mut inner = self.lock();
        inner.set_state_value(key, signature.to_owned());
        inner.chats[index].goal = None;
        Ok(true)
    }

    /// Atomically updates `goal` when the chat still holds `expected` and its last user message
    /// still matches `last_user` (if given), without hydrating the full transcript.
    pub(crate) fn set_goal_matching_review(
        &self,
        id: &str,
        expected: &crate::core::chats::Goal,
        next: crate::core::chats::Goal,
        last_user: Option<&Option<String>>,
    ) -> Result<bool, Error> {
        let mut db = self.writer();
        let index = {
            let inner = self.lock();
            let Some(index) = inner.index(id) else {
                return Ok(false);
            };
            let chat = &inner.chats[index];
            if chat.goal.as_ref() != Some(expected) {
                return Ok(false);
            }
            if last_user.is_some_and(|last| {
                crate::core::orchestration::goal::last_user_message(chat) != *last
            }) {
                return Ok(false);
            }
            if chat.goal.as_ref() == Some(&next) {
                return Ok(true);
            }
            index
        };
        let encoded = super::json(&next);
        let tx = db.transaction().map_err(err)?;
        tx.execute(
            "UPDATE chats SET goal = ?1 WHERE id = ?2",
            params![encoded, id],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        let mut inner = self.lock();
        inner.chats[index].goal = Some(next);
        Ok(true)
    }

    /// Mutate one chat (no-op if missing) and persist what changed.
    pub(crate) fn update_chat(&self, id: &str, f: impl FnOnce(&mut Chat)) -> Result<(), Error> {
        self.update_chat_with_state(id, None, |chat, _| f(chat))
    }

    pub(crate) fn update_chat_with_state(
        &self,
        id: &str,
        key: Option<&str>,
        f: impl FnOnce(&mut Chat, &mut Option<String>),
    ) -> Result<(), Error> {
        let mut db = self.writer();
        let (before, before_state, index) = {
            let Some((inner, index)) = self.whole(id, Some(&db)).transpose()? else {
                return Ok(());
            };
            let state = key.and_then(|key| inner.state.get(key).cloned());
            (inner.chats[index].chat.clone(), state, index)
        };
        let mut next = before.clone();
        let mut state = before_state.clone();
        f(&mut next, &mut state);
        let diff = ChatRowDiff::between(&before, &next);
        let state_changed = key.is_some() && state != before_state;
        // A message `f` left alone is still the one allocation, which is told without reading it.
        // One moved to another index without being reallocated only needs its `position` updated;
        // value-equal reallocations still take the full `save_message` path so an in-flight
        // deferred flush (`write_message_now`, which checks `Arc::ptr_eq`) is never dropped.
        let mut before_by_id: Option<HashMap<&str, &Arc<Message>>> = None;
        let mut repositioned = Vec::new();
        let mut changed = Vec::new();
        let same_chat = next.id == before.id;
        for (i, now) in next.messages.iter().enumerate() {
            if before
                .messages
                .get(i)
                .is_some_and(|was| Arc::ptr_eq(was, now) || was == now)
            {
                continue;
            }
            if same_chat && !before.messages.is_empty() && Arc::strong_count(now) > 1 {
                let by_id = before_by_id.get_or_insert_with(|| {
                    before
                        .messages
                        .iter()
                        .map(|message| (message.id.as_str(), message))
                        .collect()
                });
                if by_id
                    .get(now.id.as_str())
                    .is_some_and(|was| Arc::ptr_eq(was, now))
                {
                    repositioned.push(i);
                    continue;
                }
            }
            changed.push(i);
        }
        let kept: HashSet<&str> = next.messages.iter().map(|m| m.id.as_str()).collect();
        let removed: Vec<String> = before
            .messages
            .iter()
            .filter(|old| !kept.contains(old.id.as_str()))
            .map(|message| message.id.clone())
            .collect();
        let chat_changed = diff.any_metadata()
            || !removed.is_empty()
            || !repositioned.is_empty()
            || !changed.is_empty();
        let db_changed = diff.any_persisted()
            || state_changed
            || !removed.is_empty()
            || !repositioned.is_empty()
            || !changed.is_empty();
        if !chat_changed && !db_changed {
            return Ok(());
        }
        if db_changed {
            let tx = db.transaction().map_err(err)?;
            if diff.any_persisted() {
                save_chat_row(&tx, &next, Some(&before)).map_err(err)?;
            }
            if state_changed && let Some(key) = key {
                match &state {
                    Some(value) => write_state(&tx, key, value),
                    None => forget_state(&tx, key),
                }
                .map_err(err)?;
            }
            for message_id in removed {
                tx.execute(
                    "DELETE FROM messages WHERE id = ?1 AND chat_id = ?2",
                    params![message_id, next.id],
                )
                .map_err(err)?;
            }
            if !repositioned.is_empty() {
                let mut update_position = tx
                    .prepare_cached(
                        "UPDATE messages SET position = ?1 WHERE id = ?2 AND chat_id = ?3",
                    )
                    .map_err(err)?;
                for i in repositioned {
                    let message = &next.messages[i];
                    let updated = update_position
                        .execute(params![i as i64, message.id, next.id])
                        .map_err(err)?;
                    if updated == 0 {
                        save_message(&tx, &next.id, i, message).map_err(err)?;
                    }
                }
            }
            for i in changed {
                save_message(&tx, &next.id, i, &next.messages[i]).map_err(err)?;
            }
            tx.commit().map_err(err)?;
        }
        let mut inner = self.lock();
        if chat_changed {
            inner.chats[index].replace(next);
        }
        if state_changed && let Some(key) = key {
            match state {
                Some(value) => inner.set_state_value(key.to_owned(), value),
                None => inner.remove_state_value(key),
            }
        }
        Ok(())
    }

    /// Mutates one chat in memory only (no-op if missing); the next save of it writes the change.
    ///
    /// Only for a reply still streaming, whose end writes it: a chat with one is never made light,
    /// so the change cannot be dropped before then.
    pub(crate) fn update_unsaved(&self, id: &str, f: impl FnOnce(&mut Chat)) {
        let db = self.writer();
        match self.whole(id, Some(&db)) {
            None => {}
            Some(Ok((mut inner, index))) => f(&mut inner.chats[index]),
            Some(Err(e)) => {
                log::warn!(chat:% = id, error:% = e; "could not read the messages of {{chat}}: {{error}}");
            }
        }
    }

    /// Mutates one chat in place (no-op if missing) and saves only the message
    /// `message_id`. Unlike `update_chat` it copies nothing, so it is for changes
    /// confined to that message; metadata changes go through `try_update_chat_metadata`,
    /// and removing or reordering messages goes through `update_chat`.
    pub(crate) fn update_message(
        &self,
        id: &str,
        message_id: &str,
        f: impl FnOnce(&mut Chat),
    ) -> Result<(), Error> {
        self.update_message_inner(
            id,
            message_id,
            UnreadChange::Keep,
            StateChange::None,
            false,
            f,
        )
    }

    /// Like [`update_message`](Self::update_message), but always persists `message_id` even when
    /// `f` makes no further change (for example, when earlier `update_unsaved` writes must be
    /// flushed in the same transaction).
    pub(crate) fn update_message_forced(
        &self,
        id: &str,
        message_id: &str,
        f: impl FnOnce(&mut Chat),
    ) -> Result<(), Error> {
        self.update_message_inner(
            id,
            message_id,
            UnreadChange::Keep,
            StateChange::None,
            true,
            f,
        )
    }

    /// Like `update_message`, and also applies `unread` and an optional `app_state` change in the
    /// same SQLite transaction without copying the whole chat.
    pub(crate) fn update_message_with_state(
        &self,
        id: &str,
        message_id: &str,
        unread: UnreadChange,
        state: StateChange<'_>,
        f: impl FnOnce(&mut Chat),
    ) -> Result<(), Error> {
        self.update_message_inner(id, message_id, unread, state, false, f)
    }

    fn update_message_inner(
        &self,
        id: &str,
        message_id: &str,
        unread: UnreadChange,
        state: StateChange<'_>,
        force_write: bool,
        f: impl FnOnce(&mut Chat),
    ) -> Result<(), Error> {
        let mut db = self.writer();
        let key = (id.to_owned(), message_id.to_owned());
        let (message, index, unread_write, state_write) = {
            let Some((mut inner, index)) = self.whole(id, Some(&db)).transpose()? else {
                // If the chat was deleted concurrently, still clear a matching process note so it
                // never leaks in `app_state`, while never writing a new orphan key.
                if let StateChange::ClearIfFirstLine(state_key, expected) = state {
                    let matches = self
                        .lock()
                        .state
                        .get(state_key)
                        .is_some_and(|v| v.lines().next() == Some(expected));
                    if matches {
                        let tx = db.transaction().map_err(err)?;
                        forget_state(&tx, state_key).map_err(err)?;
                        tx.commit().map_err(err)?;
                        self.lock().remove_state_value(state_key);
                    }
                }
                return Ok(());
            };
            let unread_write = match unread {
                UnreadChange::Mark
                    if inner.chats[index].parent.is_none() && !inner.chats[index].unread =>
                {
                    Some(true)
                }
                UnreadChange::Clear if inner.chats[index].unread => Some(false),
                UnreadChange::Keep | UnreadChange::Mark | UnreadChange::Clear => None,
            };
            let state_write = match state {
                StateChange::None => None,
                StateChange::Set(k, v) => {
                    (inner.state.get(k).map(String::as_str) != Some(v)).then_some((k, Some(v)))
                }
                StateChange::ClearIfFirstLine(k, expected) => inner
                    .state
                    .get(k)
                    .is_some_and(|v| v.lines().next() == Some(expected))
                    .then_some((k, None)),
            };
            let before = inner.chats[index]
                .messages
                .iter()
                .find(|m| m.id == message_id)
                .map(Arc::clone);
            f(&mut inner.chats[index]);
            let after = inner.chats[index]
                .messages
                .iter()
                .enumerate()
                .find(|(_, m)| m.id == message_id)
                .map(|(position, message)| (position, Arc::clone(message)));
            let unchanged = match (&before, &after) {
                (Some(was), Some((_, now))) => Arc::ptr_eq(was, now) || was == now,
                (None, None) => true,
                _ => false,
            };
            if unchanged
                && !force_write
                && !inner.unwritten.contains_key(&key)
                && unread_write.is_none()
                && state_write.is_none()
            {
                if let Some(was) = before
                    && let Some((position, now)) = after
                    && !Arc::ptr_eq(&was, &now)
                {
                    inner.chats[index].messages[position] = was;
                }
                return Ok(());
            }
            if let Some(next_unread) = unread_write {
                inner.chats[index].unread = next_unread;
            }
            (after, index, unread_write, state_write)
        };
        let row = message.as_ref().map(|(position, msg)| {
            let saved = self.lock().saved_tools(&key);
            let row = MessageRow::new(msg, &saved);
            drop(saved);
            (*position, Arc::clone(msg), row)
        });
        if row.is_none() && unread_write.is_none() && state_write.is_none() {
            return Ok(());
        }
        let written = db.transaction().and_then(|tx| {
            if let Some((position, _, row)) = &row {
                write_message(&tx, id, *position, row)?;
            }
            match unread_write {
                Some(true) => write_state(&tx, &format!("unread:{id}"), "1")?,
                Some(false) => forget_state(&tx, &format!("unread:{id}"))?,
                None => {}
            }
            if let Some((state_key, state_value)) = state_write {
                match state_value {
                    Some(value) => write_state(&tx, state_key, value)?,
                    None => forget_state(&tx, state_key)?,
                }
            }
            tx.commit()
        });
        if let Err(e) = written {
            // The chat goes back to what is stored, so memory never runs ahead of the disk.
            // Read back rather than copied first: this runs for every piece of a streamed reply.
            if let Ok(Some(stored)) = load_chat(&db, id) {
                self.lock().chats[index].replace(stored);
            }
            return Err(err(e).into());
        }
        let mut inner = self.lock();
        if let Some((state_key, state_value)) = state_write {
            match state_value {
                Some(value) => inner.set_state_value(state_key.to_owned(), value.to_owned()),
                None => inner.remove_state_value(state_key),
            }
        }
        let Some((_, message, row)) = row else {
            return Ok(());
        };
        inner.unwritten.remove(&key);
        let note_msg = inner.chats[index]
            .messages
            .iter_mut()
            .find(|m| m.id == message_id)
            .map_or_else(
                || Arc::clone(&message),
                |live| {
                    row.trim_persisted(live);
                    Arc::clone(live)
                },
            );
        inner.note_write(key, &note_msg, row.size());
        // A reply has ended, so the chats that ran beside it may have gone quiet.
        if message.finished_at.is_some() {
            inner.lighten_unused();
        }
        Ok(())
    }

    /// Changes one message in memory like `update_message`, and writes it later: at most once
    /// every `WRITE_DELAY`, less often the longer it is, and with the message turned into text
    /// outside the lock, so a reply with many calls neither rewrites itself on each one nor holds
    /// the store meanwhile.
    pub(crate) fn update_message_later(
        &self,
        id: &str,
        message_id: &str,
        f: impl FnOnce(&mut Chat),
    ) {
        self.update_message_pending(id, message_id, f, true);
    }

    /// Changes one message in memory and marks it unwritten without flushing while it is still
    /// unfinished; an already-finished message is written immediately. Used for metadata like
    /// `TurnRecorded` that is immediately followed by `TurnCompleted` on active replies.
    pub(crate) fn update_message_deferred(
        &self,
        id: &str,
        message_id: &str,
        f: impl FnOnce(&mut Chat),
    ) {
        self.update_message_pending(id, message_id, f, false);
    }

    fn update_message_pending(
        &self,
        id: &str,
        message_id: &str,
        f: impl FnOnce(&mut Chat),
        flush_on_delay: bool,
    ) {
        let due = {
            let db = self.writer();
            let (mut inner, index) = match self.whole(id, Some(&db)) {
                None => return,
                Some(Ok(whole)) => whole,
                Some(Err(e)) => {
                    log::warn!(chat:% = id, error:% = e; "could not read the messages of {{chat}}: {{error}}");
                    return;
                }
            };
            f(&mut inner.chats[index]);
            let finished = inner.chats[index]
                .messages
                .iter()
                .find(|m| m.id == message_id)
                .is_none_or(|m| m.finished_at.is_some());
            let key = (id.to_owned(), message_id.to_owned());
            let may_rewrite = flush_on_delay && inner.may_rewrite(&key);
            let since = *inner.unwritten.entry(key).or_insert_with(Instant::now);
            finished || (may_rewrite && since.elapsed() >= WRITE_DELAY.max(inner.write_cost * 4))
        };
        if due {
            self.write_message_now(id, message_id);
        }
    }

    /// Writes the message `message_id` of the chat `id` if it changed in memory only, unless it is
    /// so long that writing it again has to wait. A later change or the reply's end writes it then.
    pub(crate) fn write_message_soon(&self, id: &str, message_id: &str) {
        let may_rewrite = self
            .lock()
            .may_rewrite(&(id.to_owned(), message_id.to_owned()));
        if may_rewrite {
            self.write_message_now(id, message_id);
        }
    }

    /// Writes the message `message_id` of the chat `id` if it changed in memory only.
    pub(crate) fn write_message_now(&self, id: &str, message_id: &str) {
        let key = (id.to_owned(), message_id.to_owned());
        let (message, since, saved) = {
            let mut inner = self.lock();
            let Some(since) = inner.unwritten.remove(&key) else {
                return;
            };
            let message = inner
                .chats
                .iter()
                .find(|t| t.id == id)
                .and_then(|t| t.messages.iter().find(|m| m.id == message_id))
                .map(Arc::clone);
            match message {
                Some(message) => (message, since, inner.saved_tools(&key)),
                None => return,
            }
        };
        let started = Instant::now();
        let row = MessageRow::new(&message, &saved);
        drop(saved);
        let mut db = self.writer();
        // A message changed meanwhile was either written by that change or left unwritten again.
        let Some(position) = self
            .lock()
            .chats
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.messages.iter().position(|m| Arc::ptr_eq(m, &message)))
        else {
            return;
        };
        let written = db.transaction().and_then(|tx| {
            write_message(&tx, id, position, &row)?;
            tx.commit()
        });
        let mut inner = self.lock();
        if let Err(e) = written {
            log::warn!(chat:% = id, error:% = e; "could not save a message of {{chat}}: {{error}}");
            inner.unwritten.entry(key).or_insert(since);
            return;
        }
        inner.write_cost = started.elapsed();
        let note_msg = inner
            .chats
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| t.messages.iter_mut().find(|m| m.id == message_id))
            .map(|live| {
                row.trim_persisted(live);
                Arc::clone(live)
            });
        if let Some(note_msg) = note_msg {
            inner.note_write(key, &note_msg, row.size());
        }
    }

    /// Writes every message of the chat `id` that changed in memory only, except those in `skip`
    /// (which the caller is about to flush synchronously via `TurnCompleted`).
    pub(crate) fn write_chat_now_except(&self, id: &str, skip: &[String]) {
        let pending: Vec<String> = self
            .lock()
            .unwritten
            .keys()
            .filter(|(chat, message)| chat == id && !skip.contains(message))
            .map(|(_, message)| message.clone())
            .collect();
        for message_id in pending {
            self.write_message_now(id, &message_id);
        }
    }
}
