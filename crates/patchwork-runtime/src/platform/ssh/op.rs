//! Questions Patchwork asks its helper on an SSH host about the folders there.
//!
//! Each [`Request`] goes to the helper as JSON on its stdin, and the [`Reply`] comes back on its
//! stdout, so nothing variable passes through the host's shell, whichever one it is: `sh`, fish,
//! `cmd` or PowerShell.

use crate::platform::Error;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::command::Spec;
use super::session::{ANSWER_LIMIT, Asked, Session};

/// The argument that answers the request on stdin.
pub const OP_ARG: &str = "--remote-op";

/// A question for the helper. Paths are the host's own; a relative one is under its home folder.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    /// The helper's version.
    Ping,
    /// The folder `path` with its links resolved.
    CanonicalDir { path: String },
    /// The folder `path`, made with its parents when it is not there, with its links resolved.
    MakeDirs { path: String },
    /// A new or empty folder `name` in `parent`, made, with its links resolved.
    CreateDir { parent: String, name: String },
    /// `rel` under `dir` with its links resolved; refused outside `dir`.
    Resolve { dir: String, rel: String },
    /// Up to `max` bytes and one more of the file `rel` under `dir`, as base64.
    Read { dir: String, rel: String, max: u64 },
    /// Deletes the file `rel` under `dir`.
    Remove { dir: String, rel: String },
    /// Deletes each file in `rels` under `dir`.
    RemoveMany { dir: String, rels: Vec<String> },
    /// Each of `rels` under `dir`: its size as a file inside `dir`, 0 for anything else that is
    /// there, and nothing when it is gone.
    Sizes { dir: String, rels: Vec<String> },
    /// The number of lines in each of `rels` under `dir`; 0 for a binary file.
    LineCounts { dir: String, rels: Vec<String> },
    /// The sub-folders of `path`, or of the home folder.
    Browse { path: Option<String> },
    /// Keeps `spec` in a private file for a later `--remote-exec`, and names it.
    Stage { spec: Spec },
    /// What is in `dir`: which of `names` are files and which are folders, which of `programs`
    /// the user's shell finds, and up to `max` bytes of each of `read`.
    Survey {
        dir: String,
        names: Vec<String>,
        programs: Vec<String>,
        read: Vec<String>,
        max: u64,
    },
    /// The modified time and size of each file git sees changed or new in `dir`, and of
    /// `.git/HEAD` and `.git/index`, with the commit HEAD names under `.git/HEAD@`.
    Poll { dir: String },
    /// [`Request::Poll`] for `dir` once it differs from `known`, looked at on the host every
    /// few seconds, or after `wait` seconds when it does not. Without `known`, at once.
    Wait {
        dir: String,
        known: Option<BTreeMap<String, String>>,
        wait: u64,
    },
    /// Runs the command `spec` describes, with `input`, base64, on its stdin, and answers with
    /// what it printed and how it ended, as [`Ran`].
    Run { spec: Spec, input: Option<String> },
    /// The tree `git add -A` would give `dir`, written without touching its index.
    Snapshot { dir: String },
    /// The tree `before` updated with `paths` as they are on disk in `dir`, excluding ignored
    /// files, written without touching `dir`'s index.
    TouchedTree {
        dir: String,
        before: String,
        paths: Vec<String>,
    },
    /// Marks the helper as in use and deletes copies of it no Patchwork has started lately.
    Prune,
}

/// The helper's answer to a [`Request`].
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reply {
    Done(serde_json::Value),
    /// The path resolves outside the folder it was given under.
    Outside,
    Failed(String),
}

/// What [`Request::Survey`] found.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Survey {
    pub files: Vec<String>,
    pub dirs: Vec<String>,
    pub programs: Vec<String>,
    /// The text of each file asked for, in order; None when it is not there.
    pub texts: Vec<Option<String>>,
}

/// How a command [`Request::Run`] ran ended.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Ran {
    /// Its exit code; None when a signal ended it.
    pub code: Option<i32>,
    /// What it printed to stdout and stderr, base64.
    pub stdout: String,
    pub stderr: String,
}

/// Asks the helper on `host`, which is copied there first if it isn't yet.
///
/// # Errors
///
/// Returns [`Error::OutsideProject`] for a path outside its folder, and an error with the
/// helper's reason when it could not answer or the host cannot be reached.
pub(super) fn call<T: DeserializeOwned>(host: &str, request: &Request) -> Result<T, Error> {
    let body = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    let installed = super::upload::helper(host)?;
    let reply = match ask(host, &installed, &body) {
        // The helper an earlier run left is gone or the host changed: look again, once.
        Err(Unanswered::Helper(_)) if installed.remembered => {
            super::upload::forget(host);
            ask(host, &super::upload::helper(host)?, &body)
        }
        reply => reply,
    };
    match reply {
        Ok(Reply::Done(value)) => serde_json::from_value(value).map_err(|e| e.to_string().into()),
        Ok(Reply::Outside) => Err(Error::OutsideProject),
        Ok(Reply::Failed(reason)) => Err(reason.into()),
        Err(Unanswered::Helper(reason)) => {
            Err(format!("Patchwork's helper on {host} failed: {reason}").into())
        }
        Err(Unanswered::Host(e)) => Err(e),
    }
}

/// Why a request got no reply.
enum Unanswered {
    /// The host could not be reached.
    Host(Error),
    /// The host was reached and the helper there did not answer, with what was said instead.
    Helper(String),
}

/// The helper's reply to `body`: from the host's session, else from a helper started for it.
fn ask(host: &str, installed: &super::upload::Installed, body: &[u8]) -> Result<Reply, Unanswered> {
    // One the session lost goes to a helper of its own too: none of these does harm twice.
    if let Asked::Reply(line) = super::session::ask(host, installed, body, ANSWER_LIMIT)
        && let Ok(reply) = serde_json::from_slice(&line)
    {
        return Ok(reply);
    }
    let out = super::command::send(host, &installed.line(&[OP_ARG]), Some(body))
        .map_err(Unanswered::Host)?;
    serde_json::from_slice(&out.stdout)
        .or_else(|_| {
            // Skip any leading banner lines printed by a noisy remote login profile before exec.
            let last = out
                .stdout
                .rsplit(|&b| b == b'\n')
                .find(|line| !line.iter().all(u8::is_ascii_whitespace))
                .unwrap_or(&[]);
            serde_json::from_slice(last)
        })
        .map_err(|_unreadable| {
            let said = String::from_utf8_lossy(&out.stderr);
            let reason = super::connection::failure_reason(&said)
                .unwrap_or("no answer")
                .to_string();
            // 255 is ssh's own failure, which looking at the helper again would not mend.
            if out.status.code() == Some(255) {
                Unanswered::Host(format!("Could not connect to {host}: {reason}").into())
            } else {
                Unanswered::Helper(reason)
            }
        })
}

/// [`Request::Poll`] for `dir` on `host`.
///
/// # Errors
///
/// Returns an error when the host cannot be reached.
pub fn poll(host: &str, dir: &str) -> Result<BTreeMap<String, String>, Error> {
    call(host, &Request::Poll { dir: dir.into() })
}

/// How long the host holds a [`Request::Wait`] that sees nothing change, in seconds. Short
/// enough that a [`Watch`] dropped meanwhile ends soon after.
const WAIT: u64 = 25;

/// How long past [`WAIT`] a [`Watch`] waits for the host's answer before it gives up on its
/// session.
const WAIT_SLACK: Duration = Duration::from_secs(60);

/// How often a [`Watch`] without a session of its own asks.
const POLL_EVERY: Duration = Duration::from_secs(3);

/// How long a [`Watch`] whose session failed to start asks without one before it tries again.
const WATCH_RETRY: Duration = Duration::from_secs(60);

/// What git sees change in a folder on a host, for a project there, which has no file events
/// to send here.
///
/// The watch keeps a session of its own, which the host holds until it sees a change: it looks
/// every few seconds, which costs nothing over the network, so a project nobody edits costs a
/// line each way every [`WAIT`] seconds and never a login. Without a session, as when the
/// helper cannot keep one, it asks every few seconds instead.
pub struct Watch {
    host: String,
    dir: String,
    session: Option<Session>,
    /// When its session last failed to start.
    failed: Option<Instant>,
    /// What the host said last.
    known: Option<BTreeMap<String, String>>,
    /// Whether the first [`Self::changes`] call reports every path in the initial snapshot
    /// instead of absorbing them silently into `known`.
    report_initial: bool,
}

impl std::fmt::Debug for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Watch")
            .field("host", &self.host)
            .field("dir", &self.dir)
            .field("session", &self.session.is_some())
            .field("report_initial", &self.report_initial)
            .finish_non_exhaustive()
    }
}

impl Watch {
    #[must_use]
    pub fn new(host: &str, dir: &str) -> Self {
        Self::with_options(host, dir, false)
    }

    /// Like [`Self::new`], except that the first [`Self::changes`] call after construction (or
    /// after [`Self::reset_known`]) reports every path in the initial snapshot rather than
    /// returning none, so edits made while connecting are not absorbed silently into `known`.
    #[must_use]
    pub fn new_reporting_initial(host: &str, dir: &str) -> Self {
        Self::with_options(host, dir, true)
    }

    fn with_options(host: &str, dir: &str, report_initial: bool) -> Self {
        Self {
            host: host.to_string(),
            dir: dir.to_string(),
            session: None,
            failed: None,
            known: None,
            report_initial,
        }
    }

    /// Forgets the last snapshot while keeping any open SSH session warm, so the next
    /// [`Self::changes`] call queries the host immediately instead of waiting on stale state.
    pub fn reset_known(&mut self) {
        self.known = None;
    }

    /// The files, relative to the folder, that changed since the last call, once some did or
    /// after about half a minute. With [`Self::new`], the first call only learns how things stand
    /// and returns none; with [`Self::new_reporting_initial`], the first call also reports every
    /// path in that initial snapshot.
    ///
    /// # Errors
    ///
    /// Returns an error when the host cannot be reached.
    pub fn changes(&mut self) -> Result<Vec<String>, Error> {
        let now = self.next()?;
        let changed = match self.known.as_ref() {
            Some(before) => before
                .iter()
                .filter(|(path, state)| now.get(*path) != Some(*state))
                .chain(now.iter().filter(|(path, _)| !before.contains_key(*path)))
                .map(|(path, _)| path.clone())
                .collect(),
            None if self.report_initial => now.keys().cloned().collect(),
            None => Vec::new(),
        };
        self.known = Some(now);
        Ok(changed)
    }

    /// What the host says about the folder next.
    fn next(&mut self) -> Result<BTreeMap<String, String>, Error> {
        let request = Request::Wait {
            dir: self.dir.clone(),
            known: self.known.clone(),
            wait: WAIT,
        };
        if let Some(state) = self.waited(&request)? {
            return Ok(state);
        }
        if self.known.is_some() {
            std::thread::sleep(POLL_EVERY);
        }
        poll(&self.host, &self.dir)
    }

    /// The answer to `request` over the watch's own session, started when it has none. None
    /// without one.
    fn waited(&mut self, request: &Request) -> Result<Option<BTreeMap<String, String>>, Error> {
        if self.session.is_none() && self.failed.is_none_or(|at| at.elapsed() >= WATCH_RETRY) {
            let installed = super::upload::helper(&self.host)?;
            match Session::open(&self.host, &installed) {
                Ok(session) => {
                    self.session = Some(session);
                    self.failed = None;
                }
                Err(e) => {
                    log::debug!(host:% = self.host, error:% = e; "could not keep a session to watch a project on {{host}}: {{error}}");
                    self.failed = Some(Instant::now());
                }
            }
        }
        let Some(session) = self.session.as_mut() else {
            return Ok(None);
        };
        let body = serde_json::to_vec(request).map_err(|e| e.to_string())?;
        let Asked::Reply(line) = session.exchange(&body, Duration::from_secs(WAIT) + WAIT_SLACK)
        else {
            self.session = None;
            return Ok(None);
        };
        match serde_json::from_slice(&line) {
            Ok(Reply::Done(value)) => serde_json::from_value(value)
                .map(Some)
                .map_err(|e| e.to_string().into()),
            Ok(Reply::Failed(reason)) => Err(reason.into()),
            Ok(Reply::Outside) => Err(Error::OutsideProject),
            Err(_) => {
                self.session = None;
                Ok(None)
            }
        }
    }
}

/// [`Request::Survey`] for `dir` on `host`.
///
/// # Errors
///
/// Returns an error when the host cannot be reached.
pub fn survey(
    host: &str,
    dir: &str,
    names: &[&str],
    programs: &[&str],
    read: &[&str],
    max: u64,
) -> Result<Survey, Error> {
    let owned = |list: &[&str]| list.iter().map(|s| (*s).to_string()).collect();
    call(
        host,
        &Request::Survey {
            dir: dir.into(),
            names: owned(names),
            programs: owned(programs),
            read: owned(read),
            max,
        },
    )
}

/// [`Request::Snapshot`] for `dir` on `host`: the tree id.
///
/// # Errors
///
/// Returns an error when the host cannot be reached or git fails there.
pub fn snapshot(host: &str, dir: &str) -> Result<String, Error> {
    call(host, &Request::Snapshot { dir: dir.into() })
}

/// [`Request::TouchedTree`] for `dir` on `host`: `before` updated with `paths` as they are on
/// disk, leaving out ignored files.
///
/// # Errors
///
/// Returns an error when the host cannot be reached or git fails there.
pub fn touched_tree(
    host: &str,
    dir: &str,
    before: &str,
    paths: &[String],
) -> Result<String, Error> {
    call(
        host,
        &Request::TouchedTree {
            dir: dir.into(),
            before: before.into(),
            paths: paths.to_vec(),
        },
    )
}

/// The folder `path` on `host`, made when it is not there, with its links resolved. A relative
/// path is under the home folder there.
///
/// # Errors
///
/// Returns an error when the host cannot be reached or the folder cannot be made.
pub fn make_dirs(host: &str, path: &str) -> Result<String, Error> {
    call(host, &Request::MakeDirs { path: path.into() })
}

/// The sub-folders of `path` on `host`, or of its home folder.
///
/// # Errors
///
/// Returns an error when the host cannot be reached or the folder cannot be read.
pub fn browse(
    host: &str,
    path: Option<&str>,
) -> Result<crate::platform::files::browse::DirListing, Error> {
    call(
        host,
        &Request::Browse {
            path: path.map(str::to_string),
        },
    )
}
