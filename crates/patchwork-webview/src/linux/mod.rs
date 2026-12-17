//! A private Wayland display for one browser, shown on surfaces of Patchwork's window.

// Rust guideline compliant 2026-10-09

mod host;
mod nested;
mod shm;
mod wayland;
mod x11;

use std::any::Any;
use std::fmt;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use raw_window_handle::{HasDisplayHandle, RawDisplayHandle, RawWindowHandle};
use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use smithay::reexports::wayland_server::{self, ListeningSocket};
use wayland_backend::client::Backend;

use self::host::Host;
use self::nested::{Connected, Nested};
use self::wayland::Wayland;
use self::x11::X11;
use crate::{Cursor, Modifiers, Pointer, View};

/// How long the window may wait for its display's thread before it goes on without it.
const PATIENCE: Duration = Duration::from_secs(2);

/// The window system Patchwork's own windows are on.
static SYSTEM: OnceLock<System> = OnceLock::new();

/// Called when the pointer's look or the copied text changed.
pub(crate) type Notify = Arc<dyn Fn() + Send + Sync>;

/// Where Patchwork's windows are.
#[derive(Debug)]
enum System {
    Wayland(Backend),
    X11,
}

/// Shows pages on the window system `window` is on. The first call counts.
///
/// Until this has run, [`Display::start`] gives nothing.
///
/// # Safety
///
/// The display `window` is on must stay connected for as long as any [`Display`] runs.
#[expect(
    unsafe_code,
    reason = "the display's lifetime is the caller's to promise"
)]
pub unsafe fn connect(window: &impl HasDisplayHandle) {
    let handle = match window.display_handle() {
        Ok(handle) => handle.as_raw(),
        Err(error) => {
            log::warn!("pages cannot be shown without the window's display: {error}");
            return;
        }
    };
    let system = match handle {
        RawDisplayHandle::Wayland(wayland) => {
            // SAFETY: a live `wl_display` that outlives its use, by this function's contract.
            System::Wayland(unsafe {
                Backend::from_foreign_display(wayland.display.as_ptr().cast())
            })
        }
        RawDisplayHandle::Xcb(_) | RawDisplayHandle::Xlib(_) => System::X11,
        other => {
            log::warn!("pages cannot be shown on {other:?}");
            return;
        }
    };
    let _ = SYSTEM.set(system);
}

/// A surface of Patchwork's window that a page can be shown on.
#[derive(Debug)]
pub struct Target(RawWindowHandle);

// SAFETY: the handle is a number or a pointer that only names the surface. It is used through
// the display's connection, which may be used from any thread.
#[expect(unsafe_code, reason = "the handle holds a pointer")]
unsafe impl Send for Target {}

impl Target {
    /// Takes the handle a window's native surface gives, or `None` for anything else.
    #[must_use]
    pub fn new(handle: &dyn Any) -> Option<Self> {
        handle.downcast_ref::<RawWindowHandle>().copied().map(Self)
    }
}

/// What the display's thread is asked to do.
enum Command {
    Attach(Target, Notify),
    Detach(Sender<()>),
    Resize(View),
    Pointer(Pointer),
    Hold(Modifiers),
    Offer(String),
    Stop,
}

/// What the display's thread leaves for others to read.
#[derive(Debug)]
struct Outside {
    cursor: Mutex<Option<Cursor>>,
    copied: Mutex<Option<String>>,
}

impl Outside {
    fn point_with(&self, cursor: Option<Cursor>) {
        *self.cursor.lock().unwrap_or_else(PoisonError::into_inner) = cursor;
    }

    fn copied(&self, text: String) {
        *self.copied.lock().unwrap_or_else(PoisonError::into_inner) = Some(text);
    }
}

/// A display of its own for one browser, which nothing else can see or draw on.
///
/// Copies are the same display. It closes with the last one, or on [`close`](Self::close).
#[derive(Clone)]
pub struct Display(Arc<Inner>);

struct Inner {
    socket: PathBuf,
    commands: Sender<Command>,
    wake: OwnedFd,
    outside: Arc<Outside>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl fmt::Debug for Display {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Display")
            .field("socket", &self.0.socket)
            .finish_non_exhaustive()
    }
}

impl Display {
    /// Opens a display whose socket is in `dir`.
    ///
    /// Gives `None` when there is no window to show pages in, as on a server.
    ///
    /// # Errors
    ///
    /// When the socket cannot be made in `dir`, or the window system lacks what it takes.
    pub fn start(dir: &Path) -> io::Result<Option<Self>> {
        let Some(system) = SYSTEM.get() else {
            return Ok(None);
        };
        let socket = dir.join("display");
        let (commands, inbox) = mpsc::channel();
        let wake = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?;
        let outside = Arc::new(Outside {
            cursor: Mutex::new(Some(Cursor::Default)),
            copied: Mutex::new(None),
        });
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("page-display".into())
            .spawn({
                let (socket, outside) = (socket.clone(), Arc::clone(&outside));
                let wake = wake.try_clone()?;
                move || match open(system, &socket, outside) {
                    Ok(running) => {
                        let _ = ready.send(Ok(()));
                        running.serve(&inbox, &wake);
                    }
                    Err(error) => {
                        let _ = ready.send(Err(io::Error::other(error.to_string())));
                    }
                }
            })?;
        started.recv().map_err(io::Error::other)??;
        Ok(Some(Self(Arc::new(Inner {
            socket,
            commands,
            wake,
            outside,
            thread: Mutex::new(Some(thread)),
        }))))
    }

    /// The display's name, for a browser's `WAYLAND_DISPLAY`.
    #[must_use]
    pub fn name(&self) -> &Path {
        &self.0.socket
    }

    /// Shows the browser on `target`, in place of wherever it was shown.
    ///
    /// `notify` is called from another thread when [`cursor`](Self::cursor) or
    /// [`take_copied`](Self::take_copied) has something new.
    ///
    /// The target must stay until [`detach`](Self::detach) came back.
    pub fn attach(&self, target: Target, notify: impl Fn() + Send + Sync + 'static) {
        self.0.send(Command::Attach(target, Arc::new(notify)));
    }

    /// Takes the browser off its target, which nothing draws on once this returns.
    pub fn detach(&self) {
        let (done, wait) = mpsc::channel();
        self.0.send(Command::Detach(done));
        if wait.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
            log::error!("a page's display did not let go of its window in time");
        }
    }

    /// Gives the browser the room it is shown in.
    pub fn resize(&self, view: View) {
        self.0.send(Command::Resize(view));
    }

    /// Passes on what the mouse did.
    pub fn pointer(&self, pointer: Pointer) {
        self.0.send(Command::Pointer(pointer));
    }

    /// Tells which keys are held, for the clicks and scrolls that follow.
    pub fn hold(&self, held: Modifiers) {
        self.0.send(Command::Hold(held));
    }

    /// Closes the display for every copy of it. The browser must have ended by then.
    ///
    /// Nothing uses the window system's connection once this returns.
    pub fn close(&self) {
        self.0.close();
    }

    /// How the page wants the pointer to look, or `None` for no pointer at all.
    #[must_use]
    pub fn cursor(&self) -> Option<Cursor> {
        *self
            .0
            .outside
            .cursor
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Text the page copied since this was last asked.
    #[must_use]
    pub fn take_copied(&self) -> Option<String> {
        self.0
            .outside
            .copied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Lets the page paste `text`.
    pub fn offer(&self, text: String) {
        self.0.send(Command::Offer(text));
    }
}

impl Inner {
    fn send(&self, command: Command) {
        // Once the thread has ended there is nothing left to ask.
        if self.commands.send(command).is_ok() {
            let _ = rustix::io::write(&self.wake, &1_u64.to_ne_bytes());
        }
    }

    fn close(&self) {
        self.send(Command::Stop);
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.close();
    }
}

/// The display as its thread holds it.
struct Running {
    display: wayland_server::Display<Nested>,
    socket: ListeningSocket,
    state: Nested,
}

fn open(
    system: &System,
    socket: &Path,
    outside: Arc<Outside>,
) -> Result<Running, Box<dyn std::error::Error>> {
    let host = match system {
        System::Wayland(backend) => Host::Wayland(Box::new(Wayland::new(backend.clone())?)),
        System::X11 => Host::X11(Box::new(X11::new()?)),
    };
    let display = wayland_server::Display::new()?;
    let state = Nested::new(display.handle(), host, outside)?;
    Ok(Running {
        display,
        socket: ListeningSocket::bind_absolute(socket.to_owned())?,
        state,
    })
}

impl Running {
    /// Runs the display until it is told to stop or the window system is gone.
    fn serve(mut self, inbox: &Receiver<Command>, wake: &OwnedFd) {
        loop {
            while let Ok(command) = inbox.try_recv() {
                if matches!(command, Command::Stop) {
                    return;
                }
                self.state.run(command);
            }
            while let Ok(Some(stream)) = self.socket.accept() {
                let connected = Arc::new(Connected::default());
                if let Err(error) = self.display.handle().insert_client(stream, connected) {
                    log::warn!("the browser could not join its display: {error}");
                }
            }
            if let Err(error) = self.display.dispatch_clients(&mut self.state) {
                log::warn!("a page's display failed: {error}");
                return;
            }
            self.state.hear();
            self.state.collect_copied();
            let due = self.state.settle();
            let _ = self.display.flush_clients();

            let browser = self.display.as_fd();
            let socket = self.socket.as_fd();
            let wait = |host: Option<BorrowedFd<'_>>| {
                // With events at hand this only looks, and does not wait.
                let due = if host.is_some() {
                    due
                } else {
                    Some(Duration::ZERO)
                };
                wait_for(host, &[browser, socket, wake.as_fd()], due)
            };
            if !self.state.host().wait(wait) {
                log::warn!("the window system closed a page's display");
                return;
            }
            let mut count = [0; 8];
            // Reading it is what makes it quiet again.
            let _ = rustix::io::read(wake, &mut count);
        }
    }
}

/// Waits until one of the files has something or `due` has passed. Gives whether `host` has.
fn wait_for(
    host: Option<BorrowedFd<'_>>,
    others: &[BorrowedFd<'_>],
    due: Option<Duration>,
) -> bool {
    let mut files: Vec<PollFd<'_>> = others
        .iter()
        .chain(host.as_ref())
        .map(|file| PollFd::from_borrowed_fd(*file, PollFlags::IN))
        .collect();
    let due = due.and_then(|due| Timespec::try_from(due).ok());
    if poll(&mut files, due.as_ref()).is_err() {
        return false;
    }
    host.is_some() && files.last().is_some_and(|host| !host.revents().is_empty())
}
