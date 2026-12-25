//! Helpers that stay running on a host and answer [`super::op`] requests a line at a time.
//!
//! Starting the helper for each request costs a new channel on the connection and a new process
//! on the host, which on a Windows host takes far longer than the answer, and from Windows, whose
//! ssh cannot share one connection, a whole login. A session pays that once: each request after
//! is one line there and one line back. A host keeps up to [`MOST_SESSIONS`] of them, so a long
//! request does not hold up the others; one that comes while all of them answer others, or that
//! none can be started for, goes to a helper of its own instead.

use crate::platform::Error;
use crate::platform::Locked;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use super::connection::{KEEP_ALIVE, ssh};
use super::upload::Installed;

/// The argument that answers one request per line on stdin until it closes.
pub const OPS_ARG: &str = "--remote-ops";

/// Each host's sessions.
static HOSTS: LazyLock<Mutex<HashMap<String, Pool>>> = LazyLock::new(Mutex::default);

/// One place for a session, empty until a request needs it.
type Slot = Arc<Mutex<Option<Session>>>;

/// The most sessions a host keeps. Where ssh shares one connection per host each is a channel
/// on it, and sshd gives a connection only a few, which agents and terminals need too. From
/// Windows each is a login of its own, and the project's git commands run over them, so a few
/// at once do not each log in.
const MOST_SESSIONS: usize = if cfg!(unix) { 1 } else { 4 };

/// The most sessions in a row that may fail to start before no more are started for [`RETRY`].
const MOST_UNANSWERED: u8 = 2;

/// How long a host whose sessions keep failing gets none, so a request does not pay for a failed
/// start each time, while one whose network came back gets them again.
const RETRY: Duration = Duration::from_secs(60);

/// How long a session waits for the initial `Ping` reply when starting up.
const PING_LIMIT: Duration = Duration::from_secs(30);

/// Maximum leading non-JSON lines skipped during session startup (for noisy shell profiles).
const MAX_BANNER_LINES: usize = 64;

/// How long a session may take over one [`super::op`] answer. A helper stuck on the host, on a
/// folder that no longer answers for one, is ended then, and the request goes to a helper of
/// its own.
pub(super) const ANSWER_LIMIT: Duration = Duration::from_secs(300);

/// A host's sessions and how they have fared.
#[derive(Default)]
struct Pool {
    sessions: Vec<Slot>,
    /// The sessions that failed to start since one last started, and when the last one did.
    unanswered: u8,
    failed: Option<Instant>,
}

/// What became of a request sent to a session.
pub(super) enum Asked {
    /// The helper's reply, a line.
    Reply(Vec<u8>),
    /// No session took it, so it was never sent and may go elsewhere.
    Unsent,
    /// It was sent, and the session ended or ran out of time before it answered. The helper may
    /// have done what it asked.
    Lost,
}

/// A helper running on a host, with the pipes to ask it over.
pub(super) struct Session {
    child: Child,
    stdin: ChildStdin,
    /// The helper's answers, a line each, read on a thread of their own so a wait for one can
    /// end. It closes when the helper does.
    replies: Receiver<Vec<u8>>,
}

impl Session {
    /// Starts the helper `installed` on `host`, and checks that it answers.
    pub(super) fn open(host: &str, installed: &Installed) -> Result<Self, Error> {
        let mut child = ssh(host)?
            // A connection that dropped ends the session within half a minute, rather than
            // leaving the request sent over it waiting out its whole time.
            .args([
                "-o",
                KEEP_ALIVE,
                "-T",
                "--",
                host,
                &installed.line(&[OPS_ARG]),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not run ssh: {e}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Could not reach ssh's input and output".into());
        };
        let (send, replies) = channel();
        std::thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                let whole = stdout
                    .read_until(b'\n', &mut line)
                    .is_ok_and(|read| read > 0 && line.ends_with(b"\n"));
                if !whole || send.send(line).is_err() {
                    return;
                }
            }
        });
        let mut session = Self {
            child,
            stdin,
            replies,
        };
        // A helper that cannot start, gone from the host or refused there, ends without a word.
        // Drain any leading login-shell banner lines until the helper's valid Ping reply arrives,
        // so subsequent requests stay in sync even on hosts with noisy shell startup scripts.
        let ping = serde_json::to_vec(&super::op::Request::Ping).map_err(|e| e.to_string())?;
        let wrote = session
            .stdin
            .write_all(&ping)
            .and_then(|()| session.stdin.write_all(b"\n"))
            .and_then(|()| session.stdin.flush());
        if wrote.is_err() {
            return Err(format!("Patchwork's helper on {host} did not answer").into());
        }
        let deadline = Instant::now() + PING_LIMIT;
        for _ in 0..=MAX_BANNER_LINES {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let Ok(line) = session.replies.recv_timeout(remaining) else {
                break;
            };
            if matches!(
                serde_json::from_slice::<super::op::Reply>(&line),
                Ok(super::op::Reply::Done(_))
            ) {
                return Ok(session);
            }
        }
        Err(format!("Patchwork's helper on {host} did not answer").into())
    }

    /// Whether the helper is still running.
    fn running(&mut self) -> bool {
        self.child.try_wait().is_ok_and(|ended| ended.is_none())
    }

    /// Sends the request `body` and reads the reply's line, waiting at most `limit`. A session
    /// that loses a request is of no more use.
    pub(super) fn exchange(&mut self, body: &[u8], limit: Duration) -> Asked {
        let sent = self
            .stdin
            .write_all(body)
            .and_then(|()| self.stdin.write_all(b"\n"))
            .and_then(|()| self.stdin.flush());
        if sent.is_err() {
            // The helper had ended, so it read none of it.
            return Asked::Unsent;
        }
        match self.replies.recv_timeout(limit) {
            Ok(line) => Asked::Reply(line),
            Err(_) => Asked::Lost,
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `slot` locked, when no other request holds it.
fn free(slot: &Slot) -> Option<MutexGuard<'_, Option<Session>>> {
    match slot.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// The reply to the request `body` from one of `host`'s sessions, which is started when none
/// is free, waiting at most `limit` for it.
///
/// [`Asked::Unsent`] when every session is answering another request, or none can be started;
/// the caller then asks a helper of its own, which reports what is wrong. A host whose sessions
/// keep failing to start gets no more of them for [`RETRY`], or until [`close`].
pub(super) fn ask(host: &str, installed: &Installed, body: &[u8], limit: Duration) -> Asked {
    let (sessions, room) = {
        let mut hosts = HOSTS.locked();
        let pool = hosts.entry(host.to_string()).or_default();
        (pool.sessions.clone(), pool.sessions.len() < MOST_SESSIONS)
    };
    for slot in &sessions {
        if let Some(mut session) = free(slot) {
            return exchange(host, installed, &mut session, body, limit);
        }
    }
    if !room {
        return Asked::Unsent;
    }
    let slot = Slot::default();
    let Some(mut session) = free(&slot) else {
        return Asked::Unsent;
    };
    if !add(host, &slot) {
        return Asked::Unsent;
    }
    exchange(host, installed, &mut session, body, limit)
}

/// Adds `slot` to `host`'s sessions, unless another request filled the last place meanwhile.
fn add(host: &str, slot: &Slot) -> bool {
    let mut hosts = HOSTS.locked();
    let pool = hosts.entry(host.to_string()).or_default();
    if pool.sessions.len() >= MOST_SESSIONS {
        return false;
    }
    pool.sessions.push(Arc::clone(slot));
    true
}

/// Sends `body` over `session`, started first when it is empty or its helper has ended.
fn exchange(
    host: &str,
    installed: &Installed,
    session: &mut Option<Session>,
    body: &[u8],
    limit: Duration,
) -> Asked {
    // One whose connection dropped while it sat idle is started anew.
    if session.as_mut().is_some_and(|s| !s.running()) {
        *session = None;
    }
    if session.is_none() {
        *session = start(host, installed);
    }
    let Some(running) = session.as_mut() else {
        return Asked::Unsent;
    };
    let asked = running.exchange(body, limit);
    if !matches!(asked, Asked::Reply(_)) {
        *session = None;
    }
    asked
}

/// A new session on `host`, unless its sessions keep failing to start.
fn start(host: &str, installed: &Installed) -> Option<Session> {
    let failing = |pool: &Pool| {
        pool.unanswered >= MOST_UNANSWERED && pool.failed.is_some_and(|at| at.elapsed() < RETRY)
    };
    if failing(HOSTS.locked().entry(host.to_string()).or_default()) {
        return None;
    }
    let opened = Session::open(host, installed);
    let mut hosts = HOSTS.locked();
    let pool = hosts.entry(host.to_string()).or_default();
    match opened {
        Ok(session) => {
            pool.unanswered = 0;
            Some(session)
        }
        Err(e) => {
            log::debug!(host:% = host, error:% = e; "could not keep a session on {{host}}: {{error}}");
            // Past the pause, the count starts again.
            if pool.failed.is_some_and(|at| at.elapsed() >= RETRY) {
                pool.unanswered = 0;
            }
            pool.unanswered = pool.unanswered.saturating_add(1);
            pool.failed = Some(Instant::now());
            None
        }
    }
}

/// Ends `host`'s sessions, so the next request starts a new one. One answering a request now
/// ends once it has.
pub(super) fn close(host: &str) {
    HOSTS.locked().remove(host);
}
