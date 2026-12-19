use crate::core::Error;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use rusqlite::{params, OptionalExtension};
use super::super::chats::{
    MessageRow, copy_outputs, load_chat, save_chat_row, save_message, write_message,
};
use crate::core::chats::Chat;
use super::{WRITE_DELAY, Held, err, Store};

impl Store {
    /// Edit only chat fields. The closure sees no messages, and the existing
    /// transcript and its output cache stay untouched even if the write fails.
    pub(crate) fn update_chat_metadata<R>(
        &self,
        id: &str,
        edit: impl FnOnce(&mut Chat) -> R,
    ) -> Result<R, Error> {
        let mut inner = self.lock();
        let index = inner
            .chats
            .iter()
            .position(|chat| chat.id == id)
            .ok_or(crate::core::chats::NOT_FOUND)?;
        let mut next = inner.chats[index].with_messages(Vec::new());
        let result = edit(&mut next);
        if next.id != id || !next.messages.is_empty() {
            return Err("A metadata update cannot replace the chat or its messages".into());
        }
        let tx = inner.conn.transaction().map_err(err)?;
        save_chat_row(&tx, &next).map_err(err)?;
        tx.commit().map_err(err)?;
        let held = &mut inner.chats[index];
        next.messages = std::mem::take(&mut held.chat.messages);
        held.chat = next;
        held.summary.take();
        Ok(result)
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
        let mut inner = self.lock();
        let tx = inner.conn.transaction().map_err(err)?;
        for t in &chats {
            save_chat_row(&tx, t).map_err(err)?;
            for (i, m) in t.messages.iter().enumerate() {
                save_message(&tx, &t.id, i, m).map_err(err)?;
            }
        }
        copy_outputs(&tx, copies).map_err(err)?;
        tx.commit().map_err(err)?;
        inner.chats.extend(chats.into_iter().map(Held::new));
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
        let mut inner = self.lock();
        let index = inner
            .chats
            .iter()
            .position(|chat| chat.id == id)
            .ok_or(crate::core::chats::NOT_FOUND)?;
        if expected.is_some_and(|goal| inner.chats[index].goal.as_ref() != Some(goal)) {
            return Ok(false);
        }
        if last_user.is_some_and(|last| {
            crate::core::orchestration::goal::last_user_message(&inner.chats[index]) != *last
        }) {
            return Ok(false);
        }
        let tx = inner.conn.transaction().map_err(err)?;
        tx.execute(
            "INSERT INTO app_state (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![format!("dismissed-goal:{id}"), signature],
        )
        .map_err(err)?;
        tx.execute("UPDATE chats SET goal = NULL WHERE id = ?1", [id])
            .map_err(err)?;
        tx.commit().map_err(err)?;
        inner.chats[index].goal = None;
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
        let mut inner = self.lock();
        let Some(index) = inner.hydrated(id).transpose()? else {
            return Ok(());
        };
        let mut state = match key {
            Some(key) => inner
                .conn
                .query_row("SELECT value FROM app_state WHERE key = ?1", [key], |row| {
                    row.get(0)
                })
                .optional()
                .map_err(err)?,
            None => None,
        };
        let mut next = inner.chats[index].chat.clone();
        f(&mut next, &mut state);
        let before = &inner.chats[index];
        // A message `f` left alone is still the one allocation, which is told without reading it.
        let changed: Vec<usize> = (0..next.messages.len())
            .filter(|&i| {
                let now = &next.messages[i];
                before
                    .messages
                    .get(i)
                    .is_none_or(|was| !Arc::ptr_eq(was, now) && was != now)
            })
            .collect();
        let kept: HashSet<&str> = next.messages.iter().map(|m| m.id.as_str()).collect();
        let removed: Vec<String> = before
            .messages
            .iter()
            .filter(|old| !kept.contains(old.id.as_str()))
            .map(|message| message.id.clone())
            .collect();
        let tx = inner.conn.transaction().map_err(err)?;
        save_chat_row(&tx, &next).map_err(err)?;
        if let Some(key) = key {
            if let Some(value) = state {
                tx.execute("INSERT INTO app_state (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value", params![key, value]).map_err(err)?;
            } else {
                tx.execute("DELETE FROM app_state WHERE key = ?1", [key])
                    .map_err(err)?;
            }
        }
        for message_id in removed {
            tx.execute(
                "DELETE FROM messages WHERE id = ?1 AND chat_id = ?2",
                params![message_id, next.id],
            )
            .map_err(err)?;
        }
        for i in changed {
            save_message(&tx, &next.id, i, &next.messages[i]).map_err(err)?;
        }
        tx.commit().map_err(err)?;
        let held = &mut inner.chats[index];
        held.chat = next;
        held.summary.take();
        Ok(())
    }

    /// Mutates one chat in memory only (no-op if missing); the next save of it writes the change.
    ///
    /// Only for a reply still streaming, whose end writes it: a chat with one is never made light,
    /// so the change cannot be dropped before then.
    pub(crate) fn update_unsaved(&self, id: &str, f: impl FnOnce(&mut Chat)) {
        let mut inner = self.lock();
        let index = match inner.hydrated(id) {
            None => return,
            Some(Ok(index)) => index,
            Some(Err(e)) => {
                log::warn!(chat:% = id, error:% = e; "could not read the messages of {{chat}}: {{error}}");
                return;
            }
        };
        f(&mut inner.chats[index]);
    }

    /// Mutates one chat in place (no-op if missing) and saves its row and the message
    /// `message_id`, if given. Unlike `update_chat` it copies nothing, so it is for
    /// changes confined to that message and the chat's own fields; removing or
    /// reordering messages goes through `update_chat`.
    pub(crate) fn update_message(
        &self,
        id: &str,
        message_id: Option<&str>,
        f: impl FnOnce(&mut Chat),
    ) -> Result<(), Error> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        let Some(index) = inner.hydrated(id).transpose()? else {
            return Ok(());
        };
        let chat = &mut inner.chats[index];
        f(chat);
        let conn = &mut inner.conn;
        let written: rusqlite::Result<_> = (|| {
            let tx = conn.transaction()?;
            save_chat_row(&tx, chat)?;
            let message = message_id
                .and_then(|mid| chat.messages.iter().enumerate().find(|(_, m)| m.id == mid));
            let mut size = None;
            if let Some((i, m)) = message {
                let row = MessageRow::new(m);
                write_message(&tx, &chat.id, i, &row)?;
                size = Some((row.size(), m.finished_at.is_some()));
            }
            tx.commit()?;
            Ok(size)
        })();
        let size = match written {
            Ok(size) => size,
            Err(e) => {
                // The chat goes back to what is stored, so memory never runs ahead of the disk.
                // Read back rather than copied first: this runs for every piece of a streamed reply.
                if let Ok(Some(stored)) = load_chat(conn, id) {
                    chat.chat = stored;
                    chat.summary.take();
                }
                return Err(err(e).into());
            }
        };
        if let Some(mid) = message_id {
            let key = (id.to_owned(), mid.to_owned());
            inner.unwritten.remove(&key);
            if let Some((size, finished)) = size {
                inner.note_write(key, size, finished);
                // A reply has ended, so the chats that ran beside it may have gone quiet.
                if finished {
                    inner.lighten_unused();
                }
            }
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
        let due = {
            let mut guard = self.lock();
            let inner = &mut *guard;
            let index = match inner.hydrated(id) {
                None => return,
                Some(Ok(index)) => index,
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
            let may_rewrite = inner.may_rewrite(&key);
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
        let (message, since) = {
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
                Some(message) => (message, since),
                None => return,
            }
        };
        let started = Instant::now();
        let row = MessageRow::new(&message);
        let mut guard = self.lock();
        let inner = &mut *guard;
        let Some(chat) = inner.chats.iter().find(|t| t.id == id) else {
            return;
        };
        // A message changed meanwhile was either written by that change or left unwritten again.
        let Some(position) = chat.messages.iter().position(|m| Arc::ptr_eq(m, &message)) else {
            return;
        };
        let written = inner.conn.transaction().and_then(|tx| {
            write_message(&tx, id, position, &row)?;
            tx.commit()
        });
        if let Err(e) = written {
            log::warn!(chat:% = id, error:% = e; "could not save a message of {{chat}}: {{error}}");
            inner.unwritten.entry(key).or_insert(since);
            return;
        }
        inner.write_cost = started.elapsed();
        inner.note_write(key, row.size(), message.finished_at.is_some());
    }

    /// Writes every message of the chat `id` that changed in memory only.
    pub(crate) fn write_chat_now(&self, id: &str) {
        let pending: Vec<String> = self
            .lock()
            .unwritten
            .keys()
            .filter(|(chat, _)| chat == id)
            .map(|(_, message)| message.clone())
            .collect();
        for message_id in pending {
            self.write_message_now(id, &message_id);
        }
    }
}
