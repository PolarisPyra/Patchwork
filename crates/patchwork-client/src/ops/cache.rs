//! Showing what the disk cache kept of a Patchwork, and keeping what changes there.

// Rust guideline compliant 2026-10-09

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use gpui::{App, BorrowAppContext as _};
use patchwork_protocol::app::ProjectInfo;
use patchwork_protocol::chats::Chat;
use patchwork_protocol::messages::Message;

use crate::cache::{Cache, Cached, KEPT_MESSAGES};
use crate::session::{Session, now_ms};
use crate::stores::Pairing;

/// How long after a change the cache is written, so a streaming reply writes once a second at
/// most.
const WRITE_AFTER: Duration = Duration::from_secs(1);

/// A change for the cache's thread to write.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Write {
    Chats(String, Vec<Chat>),
    Projects(String, Vec<ProjectInfo>),
    Messages(String, String, Vec<Message>),
    Forget(String),
}

/// What the cache was last given, to write only what changed since.
#[derive(Debug, Default)]
struct Written {
    pairing: Option<String>,
    chats: Option<Vec<Chat>>,
    projects: Option<Vec<ProjectInfo>>,
    messages: Option<(String, Vec<Message>)>,
}

impl Written {
    /// What `session` holds that the cache does not, as writes.
    fn changes(&mut self, session: &Session) -> Vec<Write> {
        let mut writes = Vec::new();
        let pairing = match (&session.connection.pairing, session.connection.saved()) {
            (Pairing::Unpaired, _) => {
                if let Some(gone) = self.pairing.take() {
                    writes.push(Write::Forget(gone));
                    *self = Self::default();
                }
                return writes;
            }
            (_, Some((address, _))) => address.to_string(),
            _ => return writes,
        };
        if self.pairing.as_deref() != Some(pairing.as_str()) {
            *self = Self {
                pairing: Some(pairing.clone()),
                ..Self::default()
            };
        }
        if self.chats.as_ref() != Some(&session.chats.list) {
            self.chats = Some(session.chats.list.clone());
            writes.push(Write::Chats(pairing.clone(), session.chats.list.clone()));
        }
        if session.projects.loaded && self.projects.as_ref() != Some(&session.projects.list) {
            self.projects = Some(session.projects.list.clone());
            writes.push(Write::Projects(
                pairing.clone(),
                session.projects.list.clone(),
            ));
        }
        if let Some(open) = session.chats.open.as_deref()
            && !session.messages.list.is_empty()
        {
            let list = &session.messages.list;
            let newest = &list[list.len().saturating_sub(KEPT_MESSAGES)..];
            let same = self
                .messages
                .as_ref()
                .is_some_and(|(id, kept)| id == open && kept.as_slice() == newest);
            if !same {
                self.messages = Some((open.to_string(), newest.to_vec()));
                writes.push(Write::Messages(pairing, open.to_string(), newest.to_vec()));
            }
        }
        writes
    }
}

impl Session {
    /// Shows what `cache` kept of the Patchwork at `pairing`, and keeps the chats, the projects
    /// and the open chat's newest messages there as they change. Unpairing forgets them.
    pub fn keep_cache(cache: Cache, pairing: Option<&str>, cx: &mut App) {
        if let Some(pairing) = pairing {
            match cache.read(pairing) {
                Ok(cached) => cx.update_global::<Self, _>(|session, _| session.show_cached(cached)),
                Err(error) => log::error!("failed to read the cache: {error:#}"),
            }
        }
        let (writes, written) = mpsc::channel::<Write>();
        let spawned = std::thread::Builder::new()
            .name("patchwork-cache".into())
            .spawn(move || {
                for write in written {
                    let done = match &write {
                        Write::Chats(pairing, chats) => cache.keep_chats(pairing, chats),
                        Write::Projects(pairing, projects) => {
                            cache.keep_projects(pairing, projects)
                        }
                        Write::Messages(pairing, chat_id, messages) => {
                            cache.keep_messages(pairing, chat_id, messages, now_ms())
                        }
                        Write::Forget(pairing) => cache.forget(pairing),
                    };
                    if let Err(error) = done {
                        log::error!("failed to write the cache: {error:#}");
                    }
                }
            });
        if let Err(error) = spawned {
            log::error!("failed to start the cache: {error:#}");
            return;
        }
        let state = Rc::new(RefCell::new(Written {
            pairing: pairing.map(str::to_string),
            ..Written::default()
        }));
        let scheduled = Rc::new(Cell::new(false));
        cx.observe_global::<Self>(move |cx| {
            if scheduled.replace(true) {
                return;
            }
            let state = Rc::clone(&state);
            let scheduled = Rc::clone(&scheduled);
            let writes = writes.clone();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(WRITE_AFTER).await;
                cx.update(|cx| {
                    scheduled.set(false);
                    for write in state.borrow_mut().changes(Self::get(cx)) {
                        let _ = writes.send(write);
                    }
                });
            })
            .detach();
        })
        .detach();
    }

    /// Fills the lists still empty with what the cache kept.
    fn show_cached(&mut self, cached: Cached) {
        if self.chats.list.is_empty() {
            self.chats.list = cached.chats;
        }
        if !self.projects.loaded
            && let Some(projects) = cached.projects
        {
            self.projects.list = projects;
            self.projects.loaded = true;
        }
        for (chat_id, messages) in cached.messages.into_iter().rev() {
            if !self.messages.has_kept(&chat_id) {
                self.messages.keep(&chat_id, messages);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::session::Session;
    use crate::stores::Pairing;

    use super::{Write, Written};

    fn connected(address: &str) -> Session {
        let mut session = Session::default();
        session.connection.pairing = Pairing::Connected(address.to_string());
        session.connection.token = Some("token".to_string());
        session
    }

    #[test]
    fn what_did_not_change_is_not_written_again() {
        let session = connected("a");
        let mut written = Written::default();
        assert_eq!(
            written.changes(&session),
            vec![Write::Chats("a".to_string(), Vec::new())]
        );
        assert_eq!(written.changes(&session), Vec::new());
    }

    #[test]
    fn unpairing_forgets_what_was_kept() {
        let mut written = Written {
            pairing: Some("a".to_string()),
            ..Written::default()
        };
        let mut session = connected("a");
        let _ = written.changes(&session);
        session.connection.pairing = Pairing::Unpaired;
        assert_eq!(
            written.changes(&session),
            vec![Write::Forget("a".to_string())]
        );
        assert_eq!(written.changes(&session), Vec::new());
    }

    #[test]
    fn nothing_is_written_while_connecting() {
        let mut session = Session::default();
        session.connection.pairing = Pairing::Connecting;
        assert_eq!(Written::default().changes(&session), Vec::new());
    }
}
