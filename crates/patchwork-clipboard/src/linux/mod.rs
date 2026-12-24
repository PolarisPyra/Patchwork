//! The clipboard on Linux, spoken to directly: a thread of its own holds a connection to the
//! display server, owns what Patchwork copies, and fetches what other apps copied, so neither a
//! copy nor a paste waits on the window's event loop or blocks it.

mod formats;
mod wayland;
mod x11;

use std::io;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui::ClipboardItem;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::pipe::{PipeFlags, pipe_with};

pub(crate) use formats::Selection;

/// How long a paste waits for another app to send the next bytes before giving up on it.
const IDLE: Duration = Duration::from_secs(2);
/// How long Patchwork keeps sending to an app that stopped reading what it asked for.
const SEND_IDLE: Duration = Duration::from_secs(5);
/// The most a paste takes in, so an app sending without end can't fill the memory.
const MOST: usize = 256 << 20;

/// A request to the clipboard thread.
pub(crate) enum Request {
    /// Own a selection with this item.
    Write(Selection, ClipboardItem),
    /// Fetch what a selection holds.
    Read(Selection, oneshot::Sender<Option<ClipboardItem>>),
    /// The app is quitting: hand what Patchwork copied to a clipboard manager, where the display
    /// server has one that keeps it, then answer.
    Quit(mpsc::Sender<()>),
}

/// What the clipboard thread can do so far, which the app reads before sending it anything.
#[derive(Debug, Default)]
pub(crate) struct Ready {
    /// Whether it owns and reads the clipboard.
    pub clipboard: AtomicBool,
    /// Whether it owns and reads the primary selection.
    pub primary: AtomicBool,
}

impl Ready {
    /// Whether the thread serves `selection`.
    pub(crate) fn serves(&self, selection: Selection) -> bool {
        match selection {
            Selection::Clipboard => self.clipboard.load(Ordering::Acquire),
            Selection::Primary => self.primary.load(Ordering::Acquire),
        }
    }

    fn set(&self, clipboard: bool, primary: bool) {
        self.clipboard.store(clipboard, Ordering::Release);
        self.primary.store(primary, Ordering::Release);
    }
}

/// The app's end of the clipboard thread.
#[derive(Debug)]
pub(crate) struct Native {
    requests: mpsc::Sender<Request>,
    wake: OwnedFd,
    pub ready: Arc<Ready>,
}

/// The display server the window is on, as gpui names it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Server {
    Wayland,
    X11,
}

impl Native {
    /// Starts the clipboard thread for `server`. It reports through [`Native::ready`] once it
    /// holds what it needs; until then, and for good if the server lacks it, the app keeps using
    /// gpui's clipboard.
    pub(crate) fn start(server: Server) -> io::Result<Self> {
        let (wake_read, wake) = pipe_with(PipeFlags::CLOEXEC | PipeFlags::NONBLOCK)?;
        let (requests, received) = mpsc::channel();
        let ready = Arc::new(Ready::default());
        let shared = Arc::clone(&ready);
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let inbox = Inbox {
                    requests: received,
                    wake: wake_read,
                };
                let outcome = match server {
                    Server::Wayland => wayland::run(&inbox, &shared),
                    Server::X11 => x11::run(&inbox, &shared),
                };
                shared.set(false, false);
                if let Err(e) = outcome {
                    log::info!(error:% = e; "the clipboard is handled by the window instead: {{error}}");
                }
                // Requests sent before the flags above were read still get an answer.
                inbox.refuse();
            })?;
        Ok(Self {
            requests,
            wake,
            ready,
        })
    }

    /// Waits, briefly, while the clipboard thread hands what Patchwork copied to a clipboard
    /// manager, so it stays on the clipboard after the app quits.
    pub(crate) fn hand_over(&self) {
        let (done, handed) = mpsc::channel();
        self.send(Request::Quit(done));
        let _ = handed.recv_timeout(Duration::from_millis(1200));
    }

    /// Hands `request` to the clipboard thread.
    pub(crate) fn send(&self, request: Request) {
        if self.requests.send(request).is_ok() {
            let _ = rustix::io::write(&self.wake, &[1]);
        }
    }
}

/// The clipboard thread's end: the requests and the file that wakes it for them.
struct Inbox {
    requests: mpsc::Receiver<Request>,
    wake: OwnedFd,
}

impl Inbox {
    /// The requests waiting, oldest first. Of several writes to the primary selection only the
    /// last is kept: selecting text by dragging sends one per frame.
    fn take(&self) -> Vec<Request> {
        let mut drained = [0; 64];
        while matches!(rustix::io::read(&self.wake, &mut drained), Ok(n) if n > 0) {}
        let mut batch: Vec<Request> = self.requests.try_iter().collect();
        let last = batch
            .iter()
            .rposition(|request| matches!(request, Request::Write(Selection::Primary, _)));
        if let Some(last) = last {
            let mut index = 0;
            batch.retain(|request| {
                let keep =
                    index >= last || !matches!(request, Request::Write(Selection::Primary, _));
                index += 1;
                keep
            });
        }
        batch
    }

    fn wake_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }

    /// Answers whatever is still waiting once the thread has stopped serving.
    fn refuse(&self) {
        for request in self.requests.try_iter() {
            match request {
                Request::Read(_, reply) => {
                    let _ = reply.send(None);
                }
                Request::Quit(done) => {
                    let _ = done.send(());
                }
                Request::Write(..) => {}
            }
        }
    }
}

/// Waits until one of `files` can be read, or `due` passes, and says which of them can.
fn wait_readable(files: &[BorrowedFd<'_>], due: Option<Duration>) -> io::Result<Vec<bool>> {
    let mut polled: Vec<PollFd<'_>> = files
        .iter()
        .map(|file| PollFd::from_borrowed_fd(*file, PollFlags::IN))
        .collect();
    let due = due.and_then(|due| Timespec::try_from(due).ok());
    loop {
        match poll(&mut polled, due.as_ref()) {
            Ok(_) => break,
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(polled
        .iter()
        .map(|file| !file.revents().is_empty())
        .collect())
}

/// Reads every pipe to its end at once, so an app that writes one format before the others
/// doesn't stall on a pipe nobody reads yet. A pipe that goes quiet for [`IDLE`], fails, or
/// passes [`MOST`] gives `None`.
fn read_pipes(pipes: Vec<OwnedFd>) -> Vec<Option<Vec<u8>>> {
    let mut bodies: Vec<Option<Vec<u8>>> = pipes.iter().map(|_| Some(Vec::new())).collect();
    let mut open: Vec<(usize, OwnedFd)> = Vec::new();
    for (index, pipe) in pipes.into_iter().enumerate() {
        if rustix::io::ioctl_fionbio(&pipe, true).is_ok() {
            open.push((index, pipe));
        } else {
            bodies[index] = None;
        }
    }
    let mut chunk = vec![0; 64 << 10];
    let mut heard = Instant::now();
    while !open.is_empty() {
        let left = IDLE.saturating_sub(heard.elapsed());
        let files: Vec<BorrowedFd<'_>> = open.iter().map(|(_, pipe)| pipe.as_fd()).collect();
        let Ok(ready) = wait_readable(&files, Some(left)) else {
            break;
        };
        if !ready.contains(&true) {
            if heard.elapsed() >= IDLE {
                break;
            }
            continue;
        }
        heard = Instant::now();
        let mut finished = Vec::new();
        for (slot, (index, pipe)) in open.iter().enumerate() {
            if !ready[slot] {
                continue;
            }
            loop {
                match rustix::io::read(pipe, &mut chunk) {
                    Ok(0) => {
                        finished.push(slot);
                        break;
                    }
                    Ok(n) => {
                        let body = bodies[*index].get_or_insert_with(Vec::new);
                        if body.len() + n > MOST {
                            bodies[*index] = None;
                            finished.push(slot);
                            break;
                        }
                        body.extend_from_slice(&chunk[..n]);
                    }
                    Err(rustix::io::Errno::AGAIN) => break,
                    Err(rustix::io::Errno::INTR) => {}
                    Err(_) => {
                        bodies[*index] = None;
                        finished.push(slot);
                        break;
                    }
                }
            }
        }
        for slot in finished.into_iter().rev() {
            open.remove(slot);
        }
    }
    // Whatever is still open went quiet: what came of it is cut short, so it is dropped.
    for (index, _) in open {
        bodies[index] = None;
    }
    bodies
}

/// Sends `bytes` to the app that asked for them through `file`. What fits in the pipe now is
/// written on the spot; the rest goes from a thread of its own, so a slow reader never holds up
/// the clipboard thread.
fn send_bytes(file: OwnedFd, bytes: Arc<[u8]>) {
    if rustix::io::ioctl_fionbio(&file, true).is_err() {
        return;
    }
    let mut sent = 0;
    loop {
        match write_some(&file, &bytes[sent..]) {
            Written::Some(n) => sent += n,
            Written::Full => break,
            Written::All | Written::Failed => return,
        }
    }
    let spawned = std::thread::Builder::new()
        .name("clipboard send".into())
        .spawn(move || {
            while sent < bytes.len() {
                match wait_writable(file.as_fd()) {
                    Ok(true) => {}
                    Ok(false) | Err(_) => return,
                }
                match write_some(&file, &bytes[sent..]) {
                    Written::Some(n) => sent += n,
                    Written::Full => {}
                    Written::All | Written::Failed => return,
                }
            }
        });
    if let Err(e) = spawned {
        log::warn!(error:% = e; "could not send what was copied to another app: {{error}}");
    }
}

enum Written {
    All,
    Some(usize),
    Full,
    Failed,
}

fn write_some(file: &OwnedFd, bytes: &[u8]) -> Written {
    if bytes.is_empty() {
        return Written::All;
    }
    match rustix::io::write(file, bytes) {
        Ok(n) if n == bytes.len() => Written::All,
        Ok(n) => Written::Some(n),
        Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => Written::Full,
        Err(_) => Written::Failed,
    }
}

/// Waits up to [`SEND_IDLE`] for room in `file`; false when none came.
fn wait_writable(file: BorrowedFd<'_>) -> io::Result<bool> {
    let mut polled = [PollFd::from_borrowed_fd(file, PollFlags::OUT)];
    let due = Timespec::try_from(SEND_IDLE).ok();
    loop {
        match poll(&mut polled, due.as_ref()) {
            Ok(0) => return Ok(false),
            Ok(_) => {
                return Ok(polled[0].revents().contains(PollFlags::OUT));
            }
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
}
