use std::sync::Arc;
use rusqlite::{Connection, OpenFlags};
use super::super::chats::{fill_outputs, read_outputs};
use crate::core::chats::Chat;
use super::{Held, Store};

impl Store {
    /// A copy of every chat. A chat not yet opened has no tool outputs.
    pub fn chats(&self) -> Vec<Chat> {
        self.lock().chats.iter().map(|t| t.chat.clone()).collect()
    }

    /// Every chat's entry in the chat list. `make` builds one the first time it is asked
    /// for, and it is kept until its chat changes.
    pub(crate) fn summaries(&self, make: impl Fn(&Chat) -> Chat) -> Vec<Arc<Chat>> {
        self.lock()
            .chats
            .iter()
            .map(|t| Arc::clone(t.summary.get_or_init(|| Arc::new(make(&t.chat)))))
            .collect()
    }

    /// Runs `f` over the chats without copying them. A chat not yet opened has no tool outputs.
    pub fn with_chats<R>(&self, f: impl FnOnce(&[Held]) -> R) -> R {
        f(&self.lock().chats)
    }

    /// A copy of the chat `id`, with its tool outputs.
    pub fn chat(&self, id: &str) -> Option<Chat> {
        self.with_chat(id, Chat::clone)
    }

    /// Runs `f` over the chat `id`, with its tool outputs, without copying it. The store is
    /// held while `f` runs, so `f` takes what it needs and leaves the work for after.
    pub fn with_chat<R>(&self, id: &str, f: impl FnOnce(&Chat) -> R) -> Option<R> {
        let mut inner = self.lock();
        let index = match inner.hydrated(id)? {
            Ok(index) => index,
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the tool outputs of {{chat}}: {{error}}");
                inner.chats.iter().position(|t| t.id == id)?
            }
        };
        Some(f(&inner.chats[index].chat))
    }

    /// A copy of the chat `id` as it is held, and whether its tool outputs are in it.
    ///
    /// Never reads the database, so it is quick enough for the UI thread; a chat not yet
    /// opened comes without its tool outputs until [`Self::read_outputs`] has run.
    pub fn chat_as_held(&self, id: &str) -> Option<(Chat, bool)> {
        let inner = self.lock();
        let held = inner.chats.iter().find(|t| t.id == id)?;
        Some((held.chat.clone(), held.outputs))
    }

    /// Reads the tool outputs of the chat `id` into memory, once, on a database connection of
    /// its own.
    ///
    /// The store stays free while the outputs load, so this is the way to open a chat from off
    /// the UI thread without the UI waiting on the store meanwhile.
    pub fn read_outputs(&self, id: &str) -> Option<Chat> {
        let path = {
            let inner = self.lock();
            let held = inner.chats.iter().find(|t| t.id == id)?;
            if held.outputs {
                return Some(held.chat.clone());
            }
            inner.conn.path().map(std::path::PathBuf::from)
        };
        // An in-memory database has no path, and is read through the store's own connection.
        let Some(path) = path.filter(|p| !p.as_os_str().is_empty()) else {
            return self.chat(id);
        };
        let saved = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|conn| read_outputs(&conn, id));
        let saved = match saved {
            Ok(saved) => saved,
            Err(e) => {
                log::warn!(chat:% = id, error:% = e; "could not read the tool outputs of {{chat}}: {{error}}");
                return None;
            }
        };
        let mut inner = self.lock();
        if let Some(held) = inner.chats.iter_mut().find(|t| t.id == id)
            && !held.outputs
        {
            // Only calls still without an output take one, so one set meanwhile is kept.
            fill_outputs(held, saved);
            held.outputs = true;
            held.cached_outputs = true;
            for other in &mut inner.chats {
                if other.id != id {
                    other.release_cached_outputs();
                }
            }
        }
        // Pin the loaded messages until the receiving pane takes its own snapshot.
        inner
            .chats
            .iter()
            .find(|t| t.id == id)
            .map(|held| held.chat.clone())
    }

    /// `(agent, session_id)` of every chat that has a session, for de-duplicating imports.
    pub fn session_keys(&self) -> Vec<(crate::core::provider::AgentKind, String)> {
        self.lock()
            .chats
            .iter()
            .filter_map(|t| Some((t.agent, t.session_id.clone()?)))
            .collect()
    }

    /// OpenCode sessions already imported as chats.
    pub fn imported_sources(&self) -> Vec<String> {
        self.lock()
            .chats
            .iter()
            .filter_map(|t| t.imported_from.clone())
            .collect()
    }
}

#[test]
fn outputs_follow_open_chats_without_losing_changes() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    {
        let store = Store::open(dir.path())?;
        store.lock().conn.execute_batch(
            r#"
            INSERT INTO chats (id,title,agent,created_at,position,access_mode) VALUES
            ('a','First','codex',1,0,'supervised'),('b','Second','codex',2,1,'supervised');
            INSERT INTO messages (id,chat_id,position,role,text,created_at,status,tools,plan,files)
            VALUES ('m','a',0,'assistant','reply',1,'complete',
            '[{"id":"call","name":"test","summary":"example","status":"done"}]','[]','[]');
            INSERT INTO tool_outputs (message_id,tool_id,output) VALUES ('m','call','saved');
        "#,
        )?;
    }
    let store = Store::open(dir.path())?;
    store.update_chat_metadata("a", |chat| chat.unread = true)?;
    let (cold, loaded) = store.chat_as_held("a").unwrap();
    assert!(cold.unread);
    assert!(!loaded);
    assert!(cold.messages[0].tools[0].output.is_none());
    drop(cold);
    let first = store.read_outputs("a").unwrap();
    store.update_chat_metadata("a", |chat| chat.unread = false)?;
    assert!(!store.chat_as_held("a").unwrap().0.unread);
    assert_eq!(first.messages[0].tools[0].output.as_deref(), Some("saved"));
    drop(store.read_outputs("b"));
    assert!(store.chat_as_held("a").unwrap().1);
    drop(first);
    store.lock().chats[0].release_cached_outputs();
    let (cold, loaded) = store.chat_as_held("a").unwrap();
    assert!(!loaded);
    assert!(cold.messages[0].tools[0].output.is_none());
    let reopened = store.chat("a").unwrap();
    assert_eq!(
        reopened.messages[0].tools[0].output.as_deref(),
        Some("saved")
    );
    drop(reopened);
    store.lock().chats[0].release_cached_outputs();
    assert!(!store.chat_as_held("a").unwrap().1);
    store.update_unsaved("a", |chat| {
        Arc::make_mut(&mut chat.messages[0]).tools[0].output = Some("new".into());
    });
    store.lock().chats[0].release_cached_outputs();
    assert_eq!(
        store.chat("a").unwrap().messages[0].tools[0]
            .output
            .as_deref(),
        Some("new")
    );
    Ok(())
}

#[test]
fn visiting_thirty_chats_releases_previous_outputs() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    {
        let store = Store::open(dir.path())?;
        store.lock().conn.execute_batch(r#"
            WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i<30)
            INSERT INTO chats (id,title,agent,created_at,position,access_mode)
            SELECT 'c'||i,'Chat','codex',1,i,'supervised' FROM seq;
            INSERT INTO messages (id,chat_id,position,role,text,created_at,status,tools,plan,files)
            SELECT 'm'||id,id,0,'assistant','reply',1,'complete',
            '[{"id":"call","name":"test","summary":"example","status":"done"}]','[]','[]' FROM chats;
            INSERT INTO tool_outputs (message_id,tool_id,output)
            SELECT id,'call',hex(zeroblob(16384)) FROM messages;
        "#)?;
    }
    let store = Store::open(dir.path())?;
    for i in 1..=30 {
        let id = format!("c{i}");
        store.update_chat_metadata(&id, |chat| chat.unread = true)?;
        assert!(!store.chat_as_held(&id).unwrap().1);
        let opened = store.read_outputs(&id).unwrap();
        store.update_chat_metadata(&id, |chat| chat.unread = false)?;
        assert_eq!(
            opened.messages[0].tools[0].output.as_ref().unwrap().len(),
            32768
        );
    }
    let bytes: usize = store.with_chats(|chats| {
        chats
            .iter()
            .flat_map(|chat| &chat.messages)
            .flat_map(|message| &message.tools)
            .filter_map(|tool| tool.output.as_ref())
            .map(String::len)
            .sum()
    });
    assert_eq!(bytes, 32768);
    Ok(())
}

/// Run each path in a fresh test process, setting COMPARE_FULL_CHAT only for the old path.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "allocates a 90 MiB database to measure time and RSS"]
fn measure_metadata_cost() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    {
        let store = Store::open(dir.path())?;
        store.lock().conn.execute_batch(r#"
            WITH RECURSIVE seq(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM seq WHERE i<30)
            INSERT INTO chats (id,title,agent,created_at,position,access_mode)
            SELECT 'c'||i,'Chat','codex',1,i,'supervised' FROM seq;
            WITH RECURSIVE turns(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM turns WHERE n<96)
            INSERT INTO messages (id,chat_id,position,role,text,created_at,status,tools,plan,files)
            SELECT 'm'||id||'-'||n,id,n,'assistant','reply',1,'complete',
            '[{"id":"call","name":"test","summary":"example","status":"done"}]','[]','[]' FROM chats CROSS JOIN turns;
            INSERT INTO tool_outputs (message_id,tool_id,output)
            SELECT id,'call',hex(zeroblob(16384)) FROM messages;
        "#)?;
    }
    let store = Store::open(dir.path())?;

    let legacy = std::env::var_os("COMPARE_FULL_CHAT").is_some();
    let rss = || {
        std::fs::read_to_string("/proc/self/status")
            .unwrap()
            .lines()
            .find(|l| l.starts_with("VmRSS:"))
            .unwrap()
            .to_owned()
    };
    let before = rss();
    let start = std::time::Instant::now();
    for i in 1..=30 {
        let id = format!("c{i}");
        if legacy {
            drop(store.chat(&id).unwrap());
            store.update_chat(&id, |t| t.unread = true)?;
        } else {
            store.update_chat_metadata(&id, |t| t.unread = true)?;
        }
    }
    eprintln!(
        "RESULT legacy={legacy} elapsed={:?} before={before} after={}",
        start.elapsed(),
        rss()
    );
    Ok(())
}
