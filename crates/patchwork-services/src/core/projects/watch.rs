//! Project file watching: working-tree, `.git`, branch, and tag changes, reported once per burst.
//!
//! Watches a project the way an editor's git view does: the working tree minus what git ignores,
//! plus the top level of `.git` for commits, staging and checkouts, and its branches and tags for
//! pushes and fetches. A burst of events is reported once, after it settles, with when each path
//! changed.
//!
//! How folders are watched depends on the platform: inotify watches one folder at a time, so
//! Linux adds a watch per folder git keeps; FSEvents and `ReadDirectoryChangesW` watch a whole tree
//! for the price of one, so other platforms watch the root and drop ignored paths as they arrive.

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use ignore::WalkBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{Event, EventKind, RecommendedWatcher};

#[cfg(target_os = "linux")]
use linux as backend;
#[cfg(not(target_os = "linux"))]
use tree as backend;

/// Quiet time that ends a burst of events.
const SETTLE: Duration = Duration::from_millis(250);
/// Longest a steady stream of events holds back a report.
const MAX_WAIT: Duration = Duration::from_secs(1);
/// How often local polling checks a repository after inotify watches are exhausted.
const LOCAL_POLL_EVERY: Duration = Duration::from_secs(2);

/// Quiet time that ends a burst of changes in a folder `settled` watches: an editor's save is
/// several.
pub(crate) const BURST: Duration = Duration::from_millis(200);

/// Watches `dirs`, each as `mode` says, and runs `on_change` on a thread named `name` once each
/// burst of changes settles. The chat ends once the watcher is dropped.
///
/// # Errors
///
/// Returns an error when the watcher cannot be created, cannot watch a folder, or its chat
/// cannot be started.
pub(crate) fn settled(
    name: &str,
    dirs: &[PathBuf],
    mode: notify::RecursiveMode,
    on_change: impl Fn() + Send + 'static,
) -> Result<RecommendedWatcher, Error> {
    use notify::Watcher as _;
    let (tx, rx) = channel();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        if !res.is_ok_and(|e| matches!(e.kind, EventKind::Access(_))) {
            let _ = tx.send(());
        }
    })
    .map_err(|e| e.to_string())?;
    for dir in dirs {
        watcher
            .watch(dir, mode)
            .map_err(|e| format!("Could not watch {}: {e}", dir.display()))?;
    }
    // Ends once the watcher is dropped, which closes the channel.
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            while rx.recv().is_ok() {
                while rx.recv_timeout(BURST).is_ok() {}
                on_change();
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(watcher)
}

/// Watches files outside any project, each named by its full path, until dropped. Each is
/// watched through its folder, so a file an editor saves by replacing it is still followed.
#[derive(Debug)]
pub struct FilesWatcher {
    _watcher: RecommendedWatcher,
}

impl FilesWatcher {
    /// Starts watching `files`. `on_change` runs on a thread of the watcher's own once each burst
    /// of changes settles, with the files it changed, named as they were given.
    ///
    /// # Errors
    ///
    /// Returns an error when the file watcher or its thread cannot be created.
    pub fn start(
        files: &[String],
        on_change: impl Fn(Vec<String>) + Send + 'static,
    ) -> Result<Self, Error> {
        let mut named: HashMap<PathBuf, String> = HashMap::new();
        let mut dirs: BTreeSet<PathBuf> = BTreeSet::new();
        for file in files {
            let path = Path::new(file);
            let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
                continue;
            };
            named.insert(path.to_path_buf(), file.clone());
            if let Ok(real) = crate::core::system::files::paths::canonicalize(dir) {
                named.insert(real.join(name), file.clone());
            }
            dirs.insert(dir.to_path_buf());
        }
        let (tx, rx) = channel::<Vec<String>>();
        let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            let hit: Vec<String> = event
                .paths
                .iter()
                .filter_map(|path| named.get(path).cloned())
                .collect();
            if !hit.is_empty() {
                let _ = tx.send(hit);
            }
        })
        .map_err(|e| e.to_string())?;
        for dir in &dirs {
            watch_or_warn(&mut watcher, dir, notify::RecursiveMode::NonRecursive);
        }
        std::thread::Builder::new()
            .name("files-watch".into())
            .spawn(move || {
                while let Ok(first) = rx.recv() {
                    let mut burst: BTreeSet<String> = first.into_iter().collect();
                    while let Ok(more) = rx.recv_timeout(BURST) {
                        burst.extend(more);
                    }
                    on_change(burst.into_iter().collect());
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { _watcher: watcher })
    }
}

/// A project-relative path, with `/` between its parts as git writes them, and when it last
/// changed in the burst.
#[derive(Debug, Clone)]
pub struct Change {
    pub path: String,
    pub at: Instant,
}

/// How long an idle-gated SSH watcher keeps its remote session warm after the last reply in the
/// folder ends, so back-to-back replies avoid reconnecting.
pub const IDLE_GRACE: Duration = Duration::from_secs(30);

/// Wake signal shared between callers that activate remote polling (such as a reply starting) and
/// idle-gated SSH watchers parked waiting for work.
#[derive(Debug, Default)]
pub struct PollWake {
    generation: Mutex<u64>,
    ready: Condvar,
}

impl PollWake {
    /// Captures the current wake generation before checking whether work is ready.
    #[must_use]
    pub fn snapshot(&self) -> u64 {
        *self.generation.locked()
    }

    /// Advances the generation and wakes every watcher parked on this signal.
    pub fn notify(&self) {
        let mut generation = self.generation.locked();
        *generation = generation.wrapping_add(1);
        drop(generation);
        self.ready.notify_all();
    }

    /// Parks until [`Self::notify`] advances the generation past `seen`.
    pub fn wait_since(&self, seen: u64) {
        let mut generation = self.generation.locked();
        while *generation == seen {
            generation = self
                .ready
                .wait(generation)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Parks until [`Self::notify`] advances the generation past `seen` or `timeout` elapses.
    pub fn wait_timeout_since(&self, seen: u64, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut generation = self.generation.locked();
        while *generation == seen {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            if remaining.is_zero() {
                break;
            }
            let (next, result) = self
                .ready
                .wait_timeout(generation, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            generation = next;
            if result.timed_out() {
                break;
            }
        }
    }
}

/// Keeps a remote polling thread alive; dropping it stops the thread and wakes it if parked.
#[derive(Debug)]
struct PollHandle {
    stopped: Arc<AtomicBool>,
    wake: Arc<PollWake>,
}

impl Drop for PollHandle {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.wake.notify();
    }
}

/// Watches until dropped.
#[derive(Debug)]
pub struct ProjectWatcher {
    _watcher: Option<Arc<Mutex<RecommendedWatcher>>>,
    /// Held while a remote project is polled; the polling thread ends once it is dropped.
    _polling: Option<PollHandle>,
}

impl ProjectWatcher {
    /// Starts watching `root`. Folders are added on a thread of the watcher's own, so this
    /// returns at once. `on_change` runs on that chat with what a burst changed; events that
    /// arrive meanwhile wait for the next call.
    ///
    /// # Errors
    ///
    /// Returns an error when the file watcher or its chat cannot be created.
    pub fn start(
        root: &Path,
        on_change: impl FnMut(Vec<Change>) + Send + 'static,
    ) -> Result<Self, Error> {
        // Events name paths under the root as the system resolves it, such as `/private/var`
        // for `/var` on macOS.
        let root = crate::core::system::files::paths::canonicalize(root)
            .unwrap_or_else(|_| root.to_path_buf());
        let (tx, rx) = channel();
        let watcher = notify::recommended_watcher(move |res| {
            let _ = tx.send((Instant::now(), res));
        })
        .map_err(|e| e.to_string())?;
        let watcher = Arc::new(Mutex::new(watcher));
        let weak = Arc::downgrade(&watcher);
        std::thread::Builder::new()
            .name("project-watch".into())
            .spawn(move || run(&root, &weak, &rx, on_change))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            _watcher: Some(watcher),
            _polling: None,
        })
    }

    /// Watches the project at `root` on an SSH host, which has no file events to send here, by
    /// having the host tell which files git sees changed once some are
    /// ([`crate::core::system::ssh::op::Watch`]).
    ///
    /// # Errors
    ///
    /// Returns an error when `root` is not remote or the polling chat cannot be created.
    pub fn poll(
        root: &str,
        mut on_change: impl FnMut(Vec<Change>) + Send + 'static,
    ) -> Result<Self, Error> {
        let at = crate::core::system::ssh::split(root).ok_or("Not a remote project")?;
        let mut watch = crate::core::system::ssh::op::Watch::new(at.host, at.path);
        let stopped = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(PollWake::default());
        let thread_stopped = Arc::clone(&stopped);
        let thread_wake = Arc::clone(&wake);
        std::thread::Builder::new()
            .name("project-poll".into())
            .spawn(move || {
                let mut failures = 0u32;
                while !thread_stopped.load(Ordering::Acquire) {
                    match watch.changes() {
                        Ok(paths) => {
                            failures = 0;
                            let at = Instant::now();
                            let changed: Vec<Change> = paths
                                .into_iter()
                                .map(|path| Change { path, at })
                                .collect();
                            if !changed.is_empty() && !thread_stopped.load(Ordering::Acquire) {
                                on_change(changed);
                            }
                        }
                        Err(e) => {
                            // A host that cannot be reached is asked less often the longer it
                            // stays so, rather than costing a login attempt every few seconds.
                            if failures == 0 {
                                log::info!(error:% = e; "could not ask the host what changed: {{error}}");
                            }
                            let delay = POLL_RETRY
                                .saturating_mul(2u32.saturating_pow(failures))
                                .min(POLL_RETRY_MAX);
                            failures = failures.saturating_add(1);
                            let seen = thread_wake.snapshot();
                            if thread_stopped.load(Ordering::Acquire) {
                                break;
                            }
                            thread_wake.wait_timeout_since(seen, delay);
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            _watcher: None,
            _polling: Some(PollHandle { stopped, wake }),
        })
    }

    /// Watches the remote project at `root` only while `active` returns true, keeping the SSH
    /// session warm for `idle_grace` after activity ends before dropping it and parking on `wake`.
    ///
    /// While parked, no SSH session or remote helper runs. On each wake from idle, the first poll
    /// emits every path in the initial snapshot so edits made during the connect window are not
    /// absorbed silently into the watcher's baseline.
    ///
    /// # Errors
    ///
    /// Returns an error when `root` is not remote or the polling thread cannot be created.
    pub fn poll_when_active(
        root: &str,
        wake: Arc<PollWake>,
        idle_grace: Duration,
        active: impl Fn() -> bool + Send + 'static,
        mut on_change: impl FnMut(Vec<Change>) + Send + 'static,
    ) -> Result<Self, Error> {
        let at = crate::core::system::ssh::split(root).ok_or("Not a remote project")?;
        let host = at.host.to_string();
        let path = at.path.to_string();
        let stopped = Arc::new(AtomicBool::new(false));
        let thread_stopped = Arc::clone(&stopped);
        let thread_wake = Arc::clone(&wake);
        std::thread::Builder::new()
            .name("project-poll-credit".into())
            .spawn(move || {
                let mut watch: Option<crate::core::system::ssh::op::Watch> = None;
                let mut idle_since: Option<Instant> = None;
                let mut failures = 0u32;
                loop {
                    let seen = thread_wake.snapshot();
                    if thread_stopped.load(Ordering::Acquire) {
                        break;
                    }
                    if !active() {
                        if watch.is_none() {
                            thread_wake.wait_since(seen);
                            continue;
                        }
                        let since = *idle_since.get_or_insert_with(Instant::now);
                        if let Some(remaining) = idle_grace.checked_sub(since.elapsed())
                            && !remaining.is_zero()
                        {
                            thread_wake.wait_timeout_since(seen, remaining);
                            continue;
                        }
                        watch = None;
                        idle_since = None;
                        failures = 0;
                        continue;
                    }
                    if idle_since.take().is_some()
                        && let Some(current) = watch.as_mut()
                    {
                        current.reset_known();
                    }
                    let current = watch.get_or_insert_with(|| {
                        crate::core::system::ssh::op::Watch::new_reporting_initial(&host, &path)
                    });
                    match current.changes() {
                        Ok(paths) => {
                            failures = 0;
                            let at = Instant::now();
                            let changed: Vec<Change> = paths
                                .into_iter()
                                .map(|path| Change { path, at })
                                .collect();
                            if !changed.is_empty() && !thread_stopped.load(Ordering::Acquire) {
                                on_change(changed);
                            }
                        }
                        Err(e) => {
                            if failures == 0 {
                                log::info!(error:% = e; "could not ask the host what changed: {{error}}");
                            }
                            let delay = POLL_RETRY
                                .saturating_mul(2u32.saturating_pow(failures))
                                .min(POLL_RETRY_MAX);
                            failures = failures.saturating_add(1);
                            let retry_seen = thread_wake.snapshot();
                            if thread_stopped.load(Ordering::Acquire) {
                                break;
                            }
                            thread_wake.wait_timeout_since(retry_seen, delay);
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            _watcher: None,
            _polling: Some(PollHandle { stopped, wake }),
        })
    }
}

type Received = (Instant, notify::Result<Event>);

/// The watcher's chat. It ends once the watcher is dropped, which closes the channel.
fn run(
    root: &Path,
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    rx: &Receiver<Received>,
    mut on_change: impl FnMut(Vec<Change>),
) {
    let Some(shared) = watcher.upgrade() else {
        return;
    };
    let mut exhausted = backend::watch_project(&mut shared.locked(), root);
    // A linked worktree keeps its HEAD and index in its own folder under the main repository's
    // `.git`, and its branches in that repository's refs: both sit outside `root`.
    let linked = LinkedGit::find(root);
    if !exhausted && let Some(linked) = &linked {
        let mut watcher = shared.locked();
        exhausted |= watch_or_warn(
            &mut watcher,
            &linked.own,
            notify::RecursiveMode::NonRecursive,
        ) == WatchStatus::Exhausted;
        for refs in ["heads", "remotes", "tags"] {
            if exhausted {
                break;
            }
            let refs = linked.common.join("refs").join(refs);
            exhausted |= watch_or_warn(&mut watcher, &refs, notify::RecursiveMode::Recursive)
                == WatchStatus::Exhausted;
        }
        // Its `packed-refs`, which a `gc` or `pack-refs` moves branches into.
        if !exhausted {
            exhausted |= watch_or_warn(
                &mut watcher,
                &linked.common,
                notify::RecursiveMode::NonRecursive,
            ) == WatchStatus::Exhausted;
        }
        let info = linked.common.join("info");
        if !exhausted && info.is_dir() {
            exhausted |= watch_or_warn(&mut watcher, &info, notify::RecursiveMode::NonRecursive)
                == WatchStatus::Exhausted;
        }
        let reftable = linked.common.join("reftable");
        if !exhausted && reftable.is_dir() {
            exhausted |=
                watch_or_warn(&mut watcher, &reftable, notify::RecursiveMode::NonRecursive)
                    == WatchStatus::Exhausted;
        }
    }
    drop(shared);
    if exhausted {
        poll_local_fallback(root, watcher, rx, &mut on_change);
        return;
    }
    let mut filter = Filter::new(root);

    let mut changed: BTreeMap<String, Instant> = BTreeMap::new();
    let mut since: Option<Instant> = None;
    loop {
        let wait = match since {
            Some(start) => MAX_WAIT.saturating_sub(start.elapsed()).min(SETTLE),
            // With nothing pending, wake rarely; any change ends the wait at once.
            None => Duration::from_secs(3600),
        };
        let received = if wait.is_zero() {
            Err(RecvTimeoutError::Timeout)
        } else {
            rx.recv_timeout(wait)
        };
        match received {
            Ok((at, Ok(event))) => {
                if matches!(event.kind, EventKind::Access(_)) {
                    continue;
                }
                let before = changed.len();
                for path in &event.paths {
                    let mapped;
                    let rel = match path.strip_prefix(root) {
                        Ok(rel) => rel,
                        Err(_) => match linked.as_ref().and_then(|l| l.as_git_path(path)) {
                            Some(git) => {
                                mapped = git;
                                &mapped
                            }
                            None => continue,
                        },
                    };
                    if rel == Path::new(".gitignore") || rel == Path::new(".git/info/exclude") {
                        filter = Filter::new(root);
                    }
                    if !filter.keeps(path, rel) {
                        continue;
                    }
                    let created_dir = matches!(event.kind, EventKind::Create(_)) && path.is_dir();
                    if created_dir && let Some(shared) = watcher.upgrade() {
                        // Files written into a new folder before its watch was in place.
                        let (inside_files, dir_exhausted) =
                            backend::dir_created(&mut shared.locked(), path);
                        for inside in inside_files {
                            if let Ok(rel) = inside.strip_prefix(root) {
                                changed.insert(git_path(rel), at);
                            }
                        }
                        if dir_exhausted {
                            changed.insert(git_path(rel), at);
                            let burst = std::mem::take(&mut changed);
                            on_change(
                                burst
                                    .into_iter()
                                    .map(|(path, at)| Change { path, at })
                                    .collect(),
                            );
                            poll_local_fallback(root, watcher, rx, &mut on_change);
                            return;
                        }
                    }
                    changed.insert(git_path(rel), at);
                }
                // A dropped event queue means anything may have changed.
                if changed.len() > before || event.need_rescan() {
                    since.get_or_insert(at);
                }
            }
            Ok((at, Err(_))) => {
                since.get_or_insert(at);
            }
            Err(RecvTimeoutError::Timeout) => {
                if since.take().is_some() {
                    let burst = std::mem::take(&mut changed);
                    on_change(
                        burst
                            .into_iter()
                            .map(|(path, at)| Change { path, at })
                            .collect(),
                    );
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Polls a local git repository periodically after inotify watches are exhausted, exiting as soon
/// as the owning [`ProjectWatcher`] is dropped.
fn poll_local_fallback(
    root: &Path,
    watcher: &Weak<Mutex<RecommendedWatcher>>,
    rx: &Receiver<Received>,
    on_change: &mut impl FnMut(Vec<Change>),
) {
    let mut prev = local_poll_snapshot(root);
    let mut next_poll = Instant::now() + LOCAL_POLL_EVERY;
    loop {
        if watcher.upgrade().is_none() {
            return;
        }
        let wait = next_poll.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(_) => {
                while rx.try_recv().is_ok() {}
                if Instant::now() < next_poll {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if watcher.upgrade().is_none() {
            return;
        }
        let next = local_poll_snapshot(root);
        let at = Instant::now();
        let mut diff = BTreeSet::new();
        for (path, stamp) in &next {
            if prev.get(path) != Some(stamp) {
                diff.insert(if path == ".git/HEAD@" {
                    ".git/HEAD".to_string()
                } else {
                    path.clone()
                });
            }
        }
        for path in prev.keys() {
            if !next.contains_key(path) {
                diff.insert(if path == ".git/HEAD@" {
                    ".git/HEAD".to_string()
                } else {
                    path.clone()
                });
            }
        }
        prev = next;
        if !diff.is_empty() {
            on_change(diff.into_iter().map(|path| Change { path, at }).collect());
        }
        next_poll = Instant::now() + LOCAL_POLL_EVERY;
    }
}

fn local_poll_snapshot(root: &Path) -> BTreeMap<String, String> {
    let root_str = root.to_string_lossy();
    let listed = crate::core::source_control::run_git(
        &root_str,
        &["ls-files", "-z", "-m", "-o", "--exclude-standard"],
    )
    .unwrap_or_default();
    let mut state = BTreeMap::new();
    for rel in listed
        .split('\0')
        .filter(|r| !r.is_empty())
        .chain([".git/HEAD", ".git/index"])
    {
        let Ok(meta) = std::fs::metadata(root.join(rel)) else {
            continue;
        };
        let (secs, nanos) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
        state.insert(rel.to_string(), format!("{secs}.{nanos}.{}", meta.len()));
    }
    if let Ok(head) = crate::core::source_control::run_git(&root_str, &["rev-parse", "HEAD"]) {
        state.insert(".git/HEAD@".to_string(), head.trim().to_string());
    }
    state
}

/// Where a linked worktree's git state lives, outside the worktree itself.
struct LinkedGit {
    /// The worktree's own git folder, holding its HEAD and index.
    own: PathBuf,
    /// The main repository's git folder, whose refs every worktree shares.
    common: PathBuf,
}

impl LinkedGit {
    /// The git folders behind `root` when its `.git` is a file, as in a linked worktree, as git
    /// itself resolves them.
    fn find(root: &Path) -> Option<Self> {
        if !root.join(".git").is_file() {
            return None;
        }
        let shown = crate::core::source_control::run_git(
            &root.to_string_lossy(),
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-dir",
                "--git-common-dir",
            ],
        )
        .ok()?;
        let mut lines = shown.lines();
        let own = crate::core::system::files::paths::canonicalize(lines.next()?).ok()?;
        let common = crate::core::system::files::paths::canonicalize(lines.next()?).ok()?;
        Some(Self { own, common })
    }

    /// `path` as the same file would sit in an ordinary `.git` folder, so the filter treats it
    /// alike: the worktree's HEAD becomes `.git/HEAD`, a branch `.git/refs/heads/<name>`, and
    /// the shared `packed-refs` and `reftable` keep their names under `.git`.
    fn as_git_path(&self, path: &Path) -> Option<PathBuf> {
        if let Ok(rel) = path.strip_prefix(&self.own) {
            return Some(Path::new(".git").join(rel));
        }
        let rel = path.strip_prefix(&self.common).ok()?;
        let shared = rel.starts_with("refs")
            || rel.starts_with("reftable")
            || rel == Path::new("packed-refs");
        shared.then(|| Path::new(".git").join(rel))
    }
}

/// `rel` as git writes paths, with `/` between parts on every platform.
fn git_path(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

// What the project watcher never watches or reports.

/// Folders never watched, even where no `.gitignore` names them.
const SKIPPED_DIRS: [&str; 3] = [".git", "node_modules", "target"];

/// Decides which event paths are reported.
struct Filter {
    /// The root `.gitignore`, `.git/info/exclude` and the user's global `core.excludesFile`.
    /// Nested ignore files are left out: git
    /// leaves the paths they name out of its status anyway, so missing one costs a refresh, not
    /// a wrong list.
    ignored: Gitignore,
}

impl Filter {
    fn new(root: &Path) -> Self {
        let mut builder = GitignoreBuilder::new(root);
        builder.add(root.join(".gitignore"));
        builder.add(root.join(".git/info/exclude"));
        if let Some(global) = ignore::gitignore::gitconfig_excludes_path() {
            builder.add(global);
        }
        let ignored = builder.build().unwrap_or_else(|_| Gitignore::empty());
        Self { ignored }
    }

    /// Whether a change to `path`, which is `rel` under the root, is reported. In `.git` its top
    /// level counts, without git's index lock, watchman's cookie files and the temporary indexes
    /// earlier builds of Patchwork wrote there, and so do its branches
    /// and tags, which is all a push changes, and its reftable in a repository that keeps refs
    /// there. Patchwork's own refs for reply snapshots don't.
    fn keeps(&self, path: &Path, rel: &Path) -> bool {
        let mut parts = rel.iter();
        let Some(first) = parts.next() else {
            return false;
        };
        if first == ".git" {
            let Some(name) = parts.next() else {
                return false;
            };
            if name == "refs" {
                let kept = parts
                    .next()
                    .is_some_and(|kind| kind == "heads" || kind == "remotes" || kind == "tags");
                return kept && rel.extension().is_none_or(|ext| ext != "lock");
            }
            if name == "reftable" {
                return rel.extension().is_none_or(|ext| ext != "lock");
            }
            return parts.next().is_none()
                && name != "index.lock"
                && !is_cookie(name)
                && !name.to_string_lossy().starts_with("patchwork-index-");
        }
        if is_cookie(rel.file_name().unwrap_or_default()) {
            return false;
        }
        let skipped = rel
            .iter()
            .any(|part| SKIPPED_DIRS.iter().any(|dir| part == *dir));
        !skipped
            && !self
                .ignored
                .matched_path_or_any_parents(path, path.is_dir())
                .is_ignore()
    }
}

/// Watchman creates a cookie file in the watched tree whenever it is queried.
fn is_cookie(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with(".watchman-cookie-")
}

/// Walks `dir` the way git sees it, hidden folders included, every ignore file applied.
#[cfg(target_os = "linux")]
fn walker(dir: &Path) -> WalkBuilder {
    let mut walk = WalkBuilder::new(dir);
    walk.hidden(false)
        .filter_entry(|entry| !SKIPPED_DIRS.iter().any(|skip| entry.file_name() == *skip));
    walk
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WatchStatus {
    Added,
    Failed,
    Exhausted,
}

fn is_watch_limit_error(error: &notify::Error) -> bool {
    matches!(error.kind, notify::ErrorKind::MaxFilesWatch)
        || matches!(
            &error.kind,
            notify::ErrorKind::Io(io)
                if io.kind() == std::io::ErrorKind::StorageFull || io.raw_os_error() == Some(28)
        )
}

/// Adds a watch on `path`, logging it when it fails; reports whether OS watch slots ran out.
fn watch_or_warn(
    watcher: &mut notify::RecommendedWatcher,
    path: &Path,
    mode: notify::RecursiveMode,
) -> WatchStatus {
    use notify::Watcher;
    match watcher.watch(path, mode) {
        Ok(()) => WatchStatus::Added,
        Err(e) if is_watch_limit_error(&e) => {
            log::warn!(
                path:% = path.display(),
                error:% = e;
                "watch limit reached at {{path}} ({{error}}); falling back to periodic git polling (raise fs.inotify.max_user_watches to restore instant watching)"
            );
            WatchStatus::Exhausted
        }
        Err(e) => {
            log::warn!(path:% = path.display(), error:% = e; "failed to watch {{path}}: {{error}}");
            WatchStatus::Failed
        }
    }
}

/// inotify watches one folder at a time, so each folder git keeps gets its own watch, and
/// ignored folders such as build output cost nothing.
#[cfg(target_os = "linux")]
mod linux {
    use std::path::{Path, PathBuf};

    use notify::{RecommendedWatcher, RecursiveMode};

    use super::{WatchStatus, walker, watch_or_warn};

    /// Watches every folder of the working tree that git keeps, the top level of `.git`, and its
    /// branches, tags, exclude rules, and reftable. Returns `true` when inotify watches ran out.
    pub(super) fn watch_project(watcher: &mut RecommendedWatcher, root: &Path) -> bool {
        if watch_tree(watcher, root).1 {
            return true;
        }
        // In a linked worktree `.git` is a file; `run` watches its git folders.
        let git_dir = root.join(".git");
        if git_dir.is_dir() {
            if watch_or_warn(watcher, &git_dir, RecursiveMode::NonRecursive)
                == WatchStatus::Exhausted
            {
                return true;
            }
            for refs in ["heads", "remotes", "tags"] {
                let refs = git_dir.join("refs").join(refs);
                if watch_or_warn(watcher, &refs, RecursiveMode::Recursive) == WatchStatus::Exhausted
                {
                    return true;
                }
            }
            let info = git_dir.join("info");
            if info.is_dir()
                && watch_or_warn(watcher, &info, RecursiveMode::NonRecursive)
                    == WatchStatus::Exhausted
            {
                return true;
            }
            // A repository in the reftable format keeps every ref there instead.
            let reftable = git_dir.join("reftable");
            if reftable.is_dir()
                && watch_or_warn(watcher, &reftable, RecursiveMode::NonRecursive)
                    == WatchStatus::Exhausted
            {
                return true;
            }
        }
        false
    }

    /// Watches a folder created after the start, unless git ignores it, and returns the files
    /// already in it (which were written before its watch was in place) plus whether inotify
    /// watches ran out. Listing its parent applies every ignore file above it.
    pub(super) fn dir_created(
        watcher: &mut RecommendedWatcher,
        dir: &Path,
    ) -> (Vec<PathBuf>, bool) {
        let Some(parent) = dir.parent() else {
            return (Vec::new(), false);
        };
        let kept = walker(parent)
            .max_depth(Some(1))
            .build()
            .flatten()
            .any(|entry| entry.path() == dir);
        if kept {
            watch_tree(watcher, dir)
        } else {
            (Vec::new(), false)
        }
    }

    /// Adds a watch on `dir` and each folder under it that git keeps; returns the files found and
    /// whether inotify watch slots ran out (aborting further watch attempts immediately).
    fn watch_tree(watcher: &mut RecommendedWatcher, dir: &Path) -> (Vec<PathBuf>, bool) {
        let mut files = Vec::new();
        for entry in walker(dir).build().flatten() {
            if entry.file_type().is_some_and(|t| t.is_dir()) {
                if watch_or_warn(watcher, entry.path(), RecursiveMode::NonRecursive)
                    == WatchStatus::Exhausted
                {
                    return (files, true);
                }
            } else {
                files.push(entry.into_path());
            }
        }
        (files, false)
    }
}

/// `FSEvents` and `ReadDirectoryChangesW` watch a whole tree for the price of one folder, so the
/// root gets one recursive watch and ignored paths are dropped as their events arrive.
#[cfg(not(target_os = "linux"))]
mod tree {
    use std::path::{Path, PathBuf};

    use notify::{RecommendedWatcher, RecursiveMode};

    use super::{WatchStatus, watch_or_warn};

    /// Watches the whole project, `.git` included, in one recursive watch.
    pub(super) fn watch_project(watcher: &mut RecommendedWatcher, root: &Path) -> bool {
        watch_or_warn(watcher, root, RecursiveMode::Recursive) == WatchStatus::Exhausted
    }

    /// A new folder is inside the recursive watch already, and its files report their own events.
    pub(super) fn dir_created(
        _watcher: &mut RecommendedWatcher,
        _dir: &Path,
    ) -> (Vec<PathBuf>, bool) {
        (Vec::new(), false)
    }
}

/// How long a project on an SSH host that could not be asked what changed waits before it is
/// asked again. It doubles with each failure in a row, up to [`POLL_RETRY_MAX`].
const POLL_RETRY: Duration = Duration::from_secs(3);
const POLL_RETRY_MAX: Duration = Duration::from_secs(60);
