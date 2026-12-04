//! Waiting on a WebSocket and on other threads at once.
//!
//! A socket's thread has two things to wait for: a frame from the other side, and something of
//! its own to send, which another thread hands it. A [`Waiter`] sleeps until either happens, so
//! the thread neither wakes on a timer to look nor leaves what it was handed waiting for one.

// Rust guideline compliant 2026-10-09

use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Duration;

use polling::{Event, Events, Poller};
use tungstenite::{Message, WebSocket};

/// The key the socket's readiness comes back under.
const SOCKET: usize = 1;

/// Sleeps a socket's thread until the socket has something to read or a [`Waker`] wakes it.
pub struct Waiter {
    poller: Arc<Poller>,
    /// The socket's stream again, which the poller watches and whose blocking mode is the
    /// socket's own.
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
pub struct Waker(Arc<Poller>);

impl Waker {
    /// Wakes the socket's thread, now or as soon as it next waits.
    pub fn wake(&self) {
        if let Err(error) = self.0.notify() {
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
        let poller = Arc::new(Poller::new()?);
        // SAFETY: the waiter owns `stream` and takes it out of the poller before dropping it.
        unsafe { poller.add(&stream, Event::none(SOCKET))? };
        Ok(Self {
            poller,
            stream,
            events: Events::new(),
        })
    }

    /// What wakes this waiter from other threads.
    #[must_use]
    pub fn waker(&self) -> Waker {
        Waker(Arc::clone(&self.poller))
    }

    /// Sleeps until the socket has something to read, a [`Waker`] wakes it, or `timeout`
    /// passes. Returns whether the socket has something to read.
    ///
    /// # Errors
    ///
    /// Returns why the system could not wait.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<bool> {
        self.poller.modify(&self.stream, Event::readable(SOCKET))?;
        self.events.clear();
        match self.poller.wait(&mut self.events, timeout) {
            Ok(_) => Ok(self.events.iter().any(|event| event.key == SOCKET)),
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
        if let Err(error) = self.poller.delete(&self.stream) {
            log::debug!("could not stop watching a socket: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};
    use std::ops::ControlFlow;
    use std::time::{Duration, Instant};

    use tungstenite::Message;

    use super::Waiter;

    fn pair() -> (
        tungstenite::WebSocket<TcpStream>,
        tungstenite::WebSocket<TcpStream>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().expect("a bound address").port();
        let accepting = std::thread::spawn(move || {
            let (stream, _) = listener.accept().expect("a connection");
            tungstenite::accept(stream).expect("a handshake")
        });
        let stream = TcpStream::connect(("127.0.0.1", port)).expect("a connection");
        let (client, _) =
            tungstenite::client(format!("ws://127.0.0.1:{port}/"), stream).expect("a handshake");
        (client, accepting.join().expect("the accepting thread"))
    }

    #[test]
    fn a_wake_from_another_thread_ends_the_wait_at_once() {
        let (client, _server) = pair();
        let mut waiter = Waiter::new(client.get_ref()).expect("a waiter");
        let waker = waiter.waker();
        let started = Instant::now();
        let waking = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            waker.wake();
        });
        let readable = waiter.wait(Some(Duration::from_secs(5))).expect("a wait");
        waking.join().expect("the waking thread");
        assert!(!readable);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn every_message_ready_is_read_and_none_is_waited_for() {
        let (mut client, mut server) = pair();
        let mut waiter = Waiter::new(client.get_ref()).expect("a waiter");
        for n in 0..3 {
            server
                .send(Message::text(n.to_string()))
                .expect("a sent message");
        }
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while seen.len() < 3 && Instant::now() < deadline {
            if waiter.wait(Some(Duration::from_secs(1))).expect("a wait") {
                let stopped = waiter
                    .read_ready(&mut client, |message| {
                        seen.push(message.to_string());
                        ControlFlow::Continue(())
                    })
                    .expect("messages");
                assert!(!stopped);
            }
        }
        assert_eq!(seen, ["0", "1", "2"]);
        assert!(
            !waiter
                .wait(Some(Duration::from_millis(20)))
                .expect("a wait"),
            "nothing is left to read"
        );
    }

    #[test]
    fn a_wait_with_nothing_to_do_lasts_its_whole_timeout() {
        let (client, _server) = pair();
        let mut waiter = Waiter::new(client.get_ref()).expect("a waiter");
        let started = Instant::now();
        assert!(
            !waiter
                .wait(Some(Duration::from_millis(60)))
                .expect("a wait")
        );
        assert!(started.elapsed() >= Duration::from_millis(50));
    }
}
