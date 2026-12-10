//! Waiting on a WebSocket and on other threads at once.
//!
//! A socket's thread has two things to wait for: a frame from the other side, and something of
//! its own to send, which another thread hands it. A [`Waiter`] sleeps until either happens, so
//! the thread neither wakes on a timer to look nor leaves what it was handed waiting for one.

use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use mio::{Events, Interest, Poll, Token};
use tungstenite::{Message, WebSocket};

/// The key the socket's readiness comes back under.
const SOCKET: Token = Token(1);
/// The key a [`Waker`]'s wake comes back under.
const WAKE: Token = Token(2);

/// Sleeps a socket's thread until the socket has something to read or a [`Waker`] wakes it.
pub struct Waiter {
    poll: Poll,
    waker: Arc<mio::Waker>,
    /// The socket's stream again, which the poll watches.
    watched: mio::net::TcpStream,
    /// The socket's stream once more, whose blocking mode is the socket's own.
    stream: TcpStream,
    events: Events,
}

impl std::fmt::Debug for Waiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Waiter").finish_non_exhaustive()
    }
}

/// Wakes the thread asleep in [`Waiter::wait`], from any other thread.
#[derive(Debug, Clone)]
pub struct Waker(Arc<mio::Waker>);

impl Waker {
    /// Wakes the socket's thread, now or as soon as it next waits.
    pub fn wake(&self) {
        if let Err(error) = self.0.wake() {
            log::warn!("could not wake a socket's thread: {error}");
        }
    }
}

impl Waiter {
    /// Watches `stream`, the TCP stream under a socket.
    ///
    /// # Errors
    ///
    /// Returns why the system gave no poller, or would not watch the stream.
    pub fn new(stream: &TcpStream) -> io::Result<Self> {
        let stream = stream.try_clone()?;
        let mut watched = mio::net::TcpStream::from_std(stream.try_clone()?);
        let poll = Poll::new()?;
        poll.registry()
            .register(&mut watched, SOCKET, Interest::READABLE)?;
        let waker = Arc::new(mio::Waker::new(poll.registry(), WAKE)?);
        Ok(Self {
            poll,
            waker,
            watched,
            stream,
            events: Events::with_capacity(8),
        })
    }

    /// What wakes this waiter from other threads.
    #[must_use]
    pub fn waker(&self) -> Waker {
        Waker(Arc::clone(&self.waker))
    }

    /// Sleeps until the socket has something to read, a [`Waker`] wakes it, or `timeout`
    /// passes. Returns whether the socket has something to read.
    ///
    /// # Errors
    ///
    /// Returns why the system could not wait.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<bool> {
        self.poll
            .registry()
            .reregister(&mut self.watched, SOCKET, Interest::READABLE)?;
        self.events.clear();
        match self.poll.poll(&mut self.events, timeout) {
            Ok(()) => Ok(self.events.iter().any(|event| event.token() == SOCKET)),
            Err(error) if error.kind() == ErrorKind::Interrupted => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Reads every message `socket` has ready and hands each to `each`, without waiting for
    /// more. Stops early when `each` breaks, and returns whether it did.
    ///
    /// # Errors
    ///
    /// Returns why the socket failed, such as the other side closing it.
    pub fn read_ready<S: Read + Write>(
        &self,
        socket: &mut WebSocket<S>,
        mut each: impl FnMut(Message) -> ControlFlow<()>,
    ) -> Result<bool, tungstenite::Error> {
        self.stream.set_nonblocking(true)?;
        let read = loop {
            match socket.read() {
                Ok(message) => {
                    if each(message).is_break() {
                        break Ok(true);
                    }
                }
                Err(tungstenite::Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                    break Ok(false);
                }
                Err(error) => break Err(error),
            }
        };
        self.stream.set_nonblocking(false)?;
        let stopped = read?;
        // An answer to a ping that did not fit while the stream would not block goes out now.
        socket.flush()?;
        Ok(stopped)
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        if let Err(error) = self.poll.registry().deregister(&mut self.watched) {
            log::debug!("could not stop watching a socket: {error}");
        }
    }
}
