//! Showing what the disk cache kept of a Patchwork, and keeping what changes there.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui::{App, BorrowAppContext as _};
use patchwork_protocol::app::ProjectInfo;
use patchwork_protocol::chats::Chat;
use patchwork_protocol::messages::{Message, MessageStatus};

use crate::cache::{Cache, Cached, KEPT_MESSAGES, PreparedWrite};
use crate::session::{Session, now_ms};
use crate::stores::Pairing;

/// How long after a change the cache is written, so a streaming reply writes once a second at
/// most.
const WRITE_AFTER: Duration = Duration::from_secs(1);

/// How long between writes of the open chat's messages while a reply streams. They are written
/// whole, so a long reply written every second would wear the disk out. Its end is written at once.
const WRITE_STREAMING_AFTER: Duration = Duration::from_secs(30);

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
    messages: Option<(String, u64)>,
    messages_at: Option<Instant>,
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
            let key = (open.to_string(), session.messages.generation);
            let same_chat = self.messages.as_ref().is_some_and(|(chat, _)| chat == open);
            let wait = same_chat
                && list.iter().any(|m| m.status == MessageStatus::Streaming)
                && self
                    .messages_at
                    .is_some_and(|at| at.elapsed() < WRITE_STREAMING_AFTER);
            if !wait && self.messages.as_ref() != Some(&key) {
                let newest = &list[list.len().saturating_sub(KEPT_MESSAGES)..];
                self.messages = Some(key);
                self.messages_at = Some(Instant::now());
                writes.push(Write::Messages(pairing, open.to_string(), newest.to_vec()));
            }
        }
        writes
    }
}

/// Drops writes superseded by a later write in the same burst, keeping chronological order.
///
/// For any pairing, a `Forget` discards every earlier write for that pairing; repeated `Chats`,
/// `Projects` or per-chat `Messages` keep only the last one.
fn coalesce_writes(writes: Vec<Write>) -> Vec<Write> {
    if writes.len() <= 1 {
        return writes;
    }
    let mut forgotten = HashSet::new();
    let mut seen_chats = HashSet::new();
    let mut seen_projects = HashSet::new();
    let mut seen_messages = HashSet::new();
    let mut kept = Vec::with_capacity(writes.len());

    for write in writes.into_iter().rev() {
        let keep = match &write {
            Write::Forget(pairing) => forgotten.insert(pairing.clone()),
            Write::Chats(pairing, _) => {
                !forgotten.contains(pairing) && seen_chats.insert(pairing.clone())
            }
            Write::Projects(pairing, _) => {
                !forgotten.contains(pairing) && seen_projects.insert(pairing.clone())
            }
            Write::Messages(pairing, chat_id, _) => {
                !forgotten.contains(pairing)
                    && seen_messages.insert((pairing.clone(), chat_id.clone()))
            }
        };
        if keep {
            kept.push(write);
        }
    }
    kept.reverse();
    kept
}

/// Pre-serializes every write in `writes` outside any SQLite transaction, logging and skipping
/// individual serialization failures so one bad write cannot roll back valid ones.
fn prepare_writes(writes: Vec<Write>) -> Vec<PreparedWrite> {
    let mut prepared = Vec::with_capacity(writes.len());
    let mut last_at = None;
    for write in writes {
        let ready = match write {
            Write::Chats(pairing, chats) => PreparedWrite::chats(pairing, &chats),
            Write::Projects(pairing, projects) => PreparedWrite::projects(pairing, &projects),
            Write::Messages(pairing, chat_id, messages) => {
                let at =
                    last_at.map_or_else(now_ms, |prev: u64| now_ms().max(prev.saturating_add(1)));
                last_at = Some(at);
                PreparedWrite::messages(pairing, chat_id, &messages, at)
            }
            Write::Forget(pairing) => Ok(PreparedWrite::forget(pairing)),
        };
        match ready {
            Ok(write) => prepared.push(write),
            Err(error) => log::error!("failed to serialize cache write: {error:#}"),
        }
    }
    prepared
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
        let (writes, written) = mpsc::channel::<Vec<Write>>();
        let spawned = std::thread::Builder::new()
            .name("patchwork-cache".into())
            .spawn(move || {
                while let Ok(mut batch) = written.recv() {
                    while let Ok(more) = written.try_recv() {
                        batch.extend(more);
                    }
                    let prepared = prepare_writes(coalesce_writes(batch));
                    if let Err(error) = cache.apply_batch(&prepared) {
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
                    let batch = state.borrow_mut().changes(Self::get(cx));
                    if !batch.is_empty() {
                        let _ = writes.send(batch);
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
                self.messages.keep_partial_cached(&chat_id, messages);
            }
        }
    }
}
