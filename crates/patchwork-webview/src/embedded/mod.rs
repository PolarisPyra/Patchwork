//! The web engine the system itself has, whose pages are shown on surfaces of Patchwork's window.
//!
//! There is no browser program to start: the engine runs its pages in processes of its own, and
//! is spoken to from here in the protocol a Chromium browser speaks over its debugging port.
//!
//! Both engines live on the thread of the windows. What other threads ask of them is sent there
//! and, where they need an answer, waited for.

// Rust guideline compliant 2026-10-09

#[cfg_attr(target_os = "windows", path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos/mod.rs")]
mod engine;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use raw_window_handle::HasWindowHandle;
use serde_json::{Value, json};

use self::engine::Engine;
pub use self::engine::Target;
use crate::View;
#[cfg(target_os = "windows")]
use crate::{Cursor, Modifiers, Pointer};
#[cfg(target_os = "macos")]
pub use self::engine::Edit;

/// How long the engine may take to start or to open a page.
const START_LIMIT: Duration = Duration::from_secs(20);

/// How long a closed engine may take to end its processes.
const END_LIMIT: Duration = Duration::from_secs(3);

/// Work for the thread of the windows.
type Job = Box<dyn FnOnce() + Send>;

/// Called when the pointer's look changed or another page is in front.
type Notify = Arc<dyn Fn() + Send + Sync>;

/// Takes what the engine made, which it does in its own time.
type Done<T> = Box<dyn FnOnce(Result<T, String>)>;

thread_local! {
    /// The engines that run, by display. Only the thread of the windows has any.
    static ENGINES: RefCell<HashMap<u64, Rc<Engine>>> = RefCell::default();
}

/// Shows pages in the window system `window` is on.
///
/// Call it on the thread of the windows. Until this has run, [`Display::start`] gives nothing.
///
/// # Safety
///
/// `window` must be a window of this process.
#[expect(unsafe_code, reason = "the window is the caller's to vouch for")]
pub unsafe fn connect(window: &impl HasWindowHandle) {
    match window.window_handle() {
        Ok(handle) => engine::connect(handle.as_raw()),
        Err(error) => log::warn!("pages cannot be shown without the window: {error}"),
    }
}

/// Runs `job` on the thread of the windows: at once when this is it.
fn on_main(job: impl FnOnce() + Send + 'static) {
    if engine::is_main() {
        job();
    } else {
        engine::post(Box::new(|| {
            // A panic must not go through the system's own frames.
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)).is_err() {
                log::error!("a page's job panicked");
            }
        }));
    }
}

/// A page the engine has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The page's name, which no other page of its display has or had.
    pub id: String,
    /// The page's address.
    pub url: String,
    /// The page that opened it, when one did.
    pub opener: Option<String>,
}

/// What an engine leaves for other threads to read.
struct Outside {
    #[cfg(target_os = "windows")]
    cursor: Mutex<Option<Cursor>>,
    notify: Mutex<Option<Notify>>,
    alive: AtomicBool,
}

impl Outside {
    /// Takes in how the page wants the pointer to look.
    #[cfg(target_os = "windows")]
    fn point_with(&self, cursor: Option<Cursor>) {
        let before = std::mem::replace(
            &mut *self.cursor.lock().unwrap_or_else(PoisonError::into_inner),
            cursor,
        );
        if before != cursor {
            self.notify();
        }
    }

    /// Tells the window that something changed.
    fn notify(&self) {
        let notify = self
            .notify
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(notify) = notify {
            notify();
        }
    }
}

/// The connections that listen to one page.
#[derive(Default)]
struct Links(RefCell<Vec<(u64, Sender<String>)>>);

impl Links {
    fn add(&self, link: u64, heard: Sender<String>) {
        self.0.borrow_mut().push((link, heard));
    }

    fn remove(&self, link: u64) {
        self.0.borrow_mut().retain(|(l, _)| *l != link);
    }

    /// Tells every connection of an event.
    fn tell(&self, method: &str, params: &Value) {
        let said = json!({"method": method, "params": params}).to_string();
        for (_, heard) in self.0.borrow().iter() {
            let _ = heard.send(said.clone());
        }
    }

    /// Answers call `id` of connection `link`.
    fn answer(&self, link: u64, id: u64, answer: Result<Value, String>) {
        let said = match answer {
            Ok(result) => json!({"id": id, "result": result}),
            Err(message) => json!({"id": id, "error": {"message": message}}),
        };
        if let Some((_, heard)) = self.0.borrow().iter().find(|(l, _)| *l == link) {
            let _ = heard.send(said.to_string());
        }
    }
}

/// The system's web engine with a profile of its own, whose page in front can be shown.
///
/// Copies are the same display. It closes with the last one, or on [`close`](Self::close).
#[derive(Clone)]
pub struct Display(Arc<Inner>);

struct Inner {
    id: u64,
    outside: Arc<Outside>,
    /// Ends when the engine's processes have.
    ended: Mutex<Receiver<()>>,
    closed: Arc<AtomicBool>,
}

impl fmt::Debug for Display {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Display")
            .field("id", &self.0.id)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Display {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl Eq for Display {}

impl Display {
    /// Starts the engine with its profile in `dir`.
    ///
    /// Gives `None` when there is no window to show pages in, as on a server. This waits for
    /// the thread of the windows, so call it from another.
    ///
    /// # Errors
    ///
    /// When the system has no web engine, or it does not start.
    pub fn start(dir: &Path) -> io::Result<Option<Self>> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if !engine::ready() {
            return Ok(None);
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let outside = Arc::new(Outside {
            #[cfg(target_os = "windows")]
            cursor: Mutex::new(Some(Cursor::Default)),
            notify: Mutex::new(None),
            alive: AtomicBool::new(true),
        });
        let (end, ended) = mpsc::channel();
        let (tell, told) = mpsc::channel();
        let (dir, told_outside) = (dir.to_path_buf(), Arc::clone(&outside));
        let closed = Arc::new(AtomicBool::new(false));
        let closed_for_start = Arc::clone(&closed);
        on_main(move || {
            Engine::start(
                &dir,
                told_outside,
                end,
                Box::new(move |engine| {
                    let _ = tell.send(engine.map(|engine| {
                        if !closed_for_start.load(Ordering::Acquire) {
                            ENGINES.with_borrow_mut(|engines| engines.insert(id, engine));
                        }
                    }));
                }),
            );
        });
        // From here on, dropping this closes the engine, also one that comes too late.
        let display = Self(Arc::new(Inner {
            id,
            outside,
            ended: Mutex::new(ended),
            closed,
        }));
        wait(&told, "start")
            .and_then(|started| started)
            .map_err(io::Error::other)?;
        Ok(Some(display))
    }

    /// Whether the engine still runs.
    #[must_use]
    pub fn alive(&self) -> bool {
        self.0.outside.alive.load(Ordering::Acquire)
    }

    /// The pages that are open.
    ///
    /// # Errors
    ///
    /// When the engine has ended or does not answer.
    pub fn pages(&self) -> io::Result<Vec<Page>> {
        self.ask(|engine, tell| {
            let _ = tell.send(Ok(engine.pages()));
        })
    }

    /// Opens a blank page and gives its name, behind the one in front with `behind`.
    ///
    /// # Errors
    ///
    /// When the page cannot be made.
    pub fn open(&self, behind: bool) -> io::Result<String> {
        self.ask(move |engine, tell| {
            engine.open(
                behind,
                Box::new(move |page| {
                    let _ = tell.send(page);
                }),
            );
        })
    }

    /// Brings `page` in front of the others.
    pub fn show(&self, page: &str) {
        let page = page.to_string();
        self.tell(move |engine| engine.show(&page));
    }

    /// Closes `page`.
    pub fn close_page(&self, page: &str) {
        let page = page.to_string();
        self.tell(move |engine| engine.close_page(&page));
    }

    /// Connects to `page`, as to the debugging port of a Chromium browser.
    ///
    /// # Errors
    ///
    /// When there is no such page.
    pub fn link(&self, page: &str) -> io::Result<(Speaker, Listener)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let link = NEXT.fetch_add(1, Ordering::Relaxed);
        let (say, heard) = mpsc::channel();
        let name = page.to_string();
        self.ask(move |engine, tell| {
            let _ = tell.send(if engine.link(&name, link, say) {
                Ok(())
            } else {
                Err("the page is closed".into())
            });
        })?;
        Ok((
            Speaker {
                display: self.clone(),
                page: page.to_string(),
                link,
            },
            Listener(heard),
        ))
    }

    /// The view the page in front is in, when there is a page.
    ///
    /// Call it on the thread of the windows.
    #[cfg(target_os = "macos")]
    #[must_use]
    pub fn target(&self) -> Option<Target> {
        self.engine()?.target()
    }

    /// Gives the window the page in front, whose view is then in no other.
    ///
    /// Call it on the thread of the windows, when the window has let go of the view it had
    /// before. `notify` is called when another page came in front, which is then to be lent
    /// in place of this one. The window has the view until [`detach`](Self::detach).
    #[cfg(target_os = "macos")]
    pub fn lend(&self, notify: impl Fn() + Send + Sync + 'static) -> Option<Target> {
        self.listen(Some(Arc::new(notify)));
        self.engine()?.lend()
    }

    /// Does `edit` in the page in front. Call it on the thread of the windows.
    #[cfg(target_os = "macos")]
    pub fn edit(&self, edit: Edit) {
        if let Some(engine) = self.engine() {
            engine.edit(edit);
        }
    }

    /// Shows the page in front on `target`, in place of wherever it was shown.
    ///
    /// Call it on the thread of the windows. `notify` is called when
    /// [`cursor`](Self::cursor) has something new or another page took the target.
    ///
    /// The target must stay until [`detach`](Self::detach) came back.
    #[cfg(target_os = "windows")]
    pub fn attach(&self, target: Target, notify: impl Fn() + Send + Sync + 'static) {
        self.listen(Some(Arc::new(notify)));
        if let Some(engine) = self.engine() {
            engine.attach(target);
        }
    }

    /// Takes the page back from the window. Call it on the thread of the windows.
    pub fn detach(&self) {
        self.listen(None);
        if let Some(engine) = self.engine() {
            engine.detach();
        }
    }

    /// Has `notify` hear of changes, in place of who did before.
    fn listen(&self, notify: Option<Notify>) {
        *self
            .0
            .outside
            .notify
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = notify;
    }

    /// Gives the pages the room they are shown in.
    pub fn resize(&self, view: View) {
        self.tell(move |engine| engine.resize(view));
    }

    /// Passes on what the mouse did, where the window gets that rather than the page.
    #[cfg(target_os = "windows")]
    pub fn pointer(&self, pointer: Pointer) {
        self.tell(move |engine| engine.pointer(pointer));
    }

    /// Tells which keys are held, for the clicks and scrolls that follow.
    #[cfg(target_os = "windows")]
    pub fn hold(&self, held: Modifiers) {
        self.tell(move |engine| engine.hold(held));
    }

    /// Closes every page and ends the engine, for every copy of the display.
    pub fn close(&self) {
        self.0.close();
    }

    /// How the page wants the pointer to look, or `None` for no pointer at all.
    #[cfg(target_os = "windows")]
    #[must_use]
    pub fn cursor(&self) -> Option<Cursor> {
        *self
            .0
            .outside
            .cursor
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine itself, on the thread of the windows.
    fn engine(&self) -> Option<Rc<Engine>> {
        ENGINES.with_borrow(|engines| engines.get(&self.0.id).cloned())
    }

    /// Has the engine do `what`, when it still runs.
    fn tell(&self, what: impl FnOnce(&Rc<Engine>) + Send + 'static) {
        let id = self.0.id;
        on_main(move || {
            // Taken out first, as the engine can call back in here.
            if let Some(engine) = ENGINES.with_borrow(|engines| engines.get(&id).cloned()) {
                what(&engine);
            }
        });
    }

    /// Asks the engine, which answers through the sender it is given.
    fn ask<T: Send + 'static>(
        &self,
        what: impl FnOnce(&Rc<Engine>, Sender<Result<T, String>>) + Send + 'static,
    ) -> io::Result<T> {
        let (tell, told) = mpsc::channel();
        self.tell(move |engine| what(engine, tell));
        wait(&told, "answer")
            .and_then(|answer| answer)
            .map_err(io::Error::other)
    }
}

/// Waits for the thread of the windows to `told` that the engine did `what`.
fn wait<T>(told: &Receiver<T>, what: &str) -> Result<T, String> {
    let limit = if engine::is_main() {
        // What did not happen at once waits for this thread, so waiting here would not end.
        Duration::ZERO
    } else {
        START_LIMIT
    };
    told.recv_timeout(limit).map_err(|error| match error {
        RecvTimeoutError::Timeout => format!("the web engine did not {what} in time"),
        RecvTimeoutError::Disconnected => "the web engine has ended".into(),
    })
}

impl Inner {
    fn close(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.outside.alive.store(false, Ordering::Release);
        let id = self.id;
        on_main(move || {
            let engine = ENGINES.with_borrow_mut(|engines| engines.remove(&id));
            if let Some(engine) = engine {
                engine.close();
            }
        });
        if !engine::is_main() {
            let ended = self.ended.lock().unwrap_or_else(PoisonError::into_inner);
            // It ends by saying so or by letting go of the sender.
            if ended.recv_timeout(END_LIMIT) == Err(RecvTimeoutError::Timeout) {
                log::debug!("a web engine's processes outlived it");
            }
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.close();
    }
}

/// The speaking half of a connection to a page, which ends the connection when dropped.
#[derive(Debug)]
pub struct Speaker {
    display: Display,
    page: String,
    link: u64,
}

impl Speaker {
    /// Sends one message of the protocol. When the page is gone the [`Listener`] says so.
    pub fn send(&self, message: String) {
        let (page, link) = (self.page.clone(), self.link);
        self.display.tell(move |engine| {
            let Ok(message) = serde_json::from_str::<Value>(&message) else {
                log::error!("a page was sent something that is not a message");
                return;
            };
            let id = message["id"].as_u64().unwrap_or_default();
            let method = message["method"].as_str().unwrap_or_default();
            engine.say(&page, link, id, method, &message["params"]);
        });
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        let (page, link) = (std::mem::take(&mut self.page), self.link);
        self.display.tell(move |engine| engine.unlink(&page, link));
    }
}

/// The listening half of a connection to a page.
#[derive(Debug)]
pub struct Listener(Receiver<String>);

impl Listener {
    /// Waits for the next message, for no longer than `limit` when there is one.
    ///
    /// Gives `None` when none came in time.
    ///
    /// # Errors
    ///
    /// When the page is closed, or the [`Speaker`] was dropped.
    pub fn next(&self, limit: Option<Duration>) -> io::Result<Option<String>> {
        let heard = match limit {
            Some(limit) => match self.0.recv_timeout(limit) {
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => None,
                Ok(message) => Some(message),
            },
            None => self.0.recv().ok(),
        };
        heard
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::ConnectionAborted, "the page is closed"))
    }
}
