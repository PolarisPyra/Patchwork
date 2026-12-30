//! Deleting stale task worktrees from the settings: removes the folder of every task worktree
//! no task or terminal is working in, and keeps its branch and tasks, so a task's next turn makes its
//! worktree again where it was. A worktree whose tasks were all deleted goes with its record, and
//! its branch too once the project has all of it.

use std::collections::HashSet;
use std::fs::File;
use std::io::{ErrorKind, Read as _};
use std::path::Path;

use crate::core::Core;
use crate::core::settings::KeepWorktrees;
use crate::core::system::processes::running;
use crate::core::system::ssh;
use crate::core::source_control;

use super::git::{git, in_progress, locked, main_top, merge_lock, off_branch};
use super::state::Worktree;
use super::condition::{Condition, condition};

#[derive(Debug, PartialEq, Eq)]
pub struct CleanupCandidate {
    pub worktree: Worktree,
    pub tasks: Vec<String>,
    owners: Vec<String>,
    keep: KeepWorktrees,
    head: String,
}

enum Cleanup<'a> {
    Preview(&'a mut Vec<CleanupCandidate>),
    Confirm(&'a [CleanupCandidate]),
    All,
}

impl Core {
    #[must_use]
    pub fn preview_worktree_cleanup(&self, open: Option<&str>) -> Vec<CleanupCandidate> {
        let mut candidates = Vec::new();
        self.cleanup_worktrees(open, Cleanup::Preview(&mut candidates));
        candidates.sort_by(|a, b| a.worktree.top.cmp(&b.worktree.top));
        candidates
    }

    pub fn clean_reviewed_worktrees(
        &self,
        open: Option<&str>,
        candidates: &[CleanupCandidate],
    ) -> usize {
        self.cleanup_worktrees(open, Cleanup::Confirm(candidates))
    }

    /// Removes the folder of every stale task worktree, once for each worktree, and returns how
    /// many it removed. A worktree the keep setting keeps, a task is running in, or a merge,
    /// update or other step holds, stays.
    pub fn delete_stale_worktrees(&self, open: Option<&str>) -> usize {
        self.cleanup_worktrees(open, Cleanup::All)
    }

    fn cleanup_worktrees(&self, open: Option<&str>, mut mode: Cleanup<'_>) -> usize {
        let keep = self.store.settings().worktrees.cleanup.keep;
        let mut seen = HashSet::new();
        let mut removed = 0;
        let snapshot = self.worktree_records_by_top();
        for (id, worktree) in &snapshot.records {
            if worktree.parked || !self.owns(worktree) {
                continue;
            }
            if !seen.insert(worktree.top.as_str()) {
                continue;
            }
            if let Cleanup::Confirm(items) = &mode
                && !items
                    .iter()
                    .any(|c| c.worktree == *worktree && c.keep == keep)
            {
                continue;
            }
            let sharers = snapshot
                .by_top
                .get(&worktree.top)
                .map_or(&[][..], Vec::as_slice);
            if open.is_some_and(|open| sharers.iter().any(|id| id == open)) {
                continue;
            }
            // A worktree whose tasks were all deleted, kept as the project keeps those, is held
            // by its record's id, which names the same folder.
            let owner = sharers
                .iter()
                .filter_map(|id| {
                    self.store
                        .with_chat_as_held(id, |t| (t.created_at, t.id.clone()))
                })
                .min_by_key(|(created_at, _)| *created_at)
                .map_or_else(|| id.clone(), |(_, id)| id);
            match self.delete_if_stale(keep, &owner, worktree, &mut mode) {
                Ok(true) => removed += 1,
                Ok(false) => {}
                Err(e) => {
                    log::warn!(branch:% = worktree.branch, error:% = e; "could not delete the worktree on {{branch}}: {{error}}");
                }
            }
        }
        removed
    }

    /// Removes the folder of `worktree`, which `owner` made, unless its link to its repository
    /// broke, a task or its agent is in it, a step holds it, it is locked or off its branch, or
    /// `keep` keeps it. Returns whether it did. When `owner` was deleted, the worktree goes with
    /// every record of it.
    fn delete_if_stale(
        &self,
        keep: KeepWorktrees,
        owner: &str,
        worktree: &Worktree,
        mode: &mut Cleanup<'_>,
    ) -> Result<bool, crate::core::Error> {
        let Some(top) = main_top(&worktree.top) else {
            return Ok(false);
        };
        if ssh::is_remote(&top) || !Path::new(&worktree.top).is_dir() {
            return Ok(false);
        }
        // Taken before the busy check, which a turn makes after claiming its start.
        let Ok(_step) = self.hold_worktree(owner) else {
            return Ok(false);
        };
        if condition(worktree, &top) != Condition::Present
            || self.busy(owner)
            || self.agent_up(owner)
            || in_progress(&worktree.top)
            || locked(&worktree.top)
            // Committing to another branch, or a detached HEAD the folder takes with it, would
            // leave the work where its record doesn't find it.
            || off_branch(worktree).is_some()
            || self.worked_in(&worktree.top)
        {
            return Ok(false);
        }
        let _merging = merge_lock(&top, || {})?;
        if kept(worktree, keep)? {
            return Ok(false);
        }
        if !matches!(mode, Cleanup::All) {
            let mut owners = self.sharers(&worktree.top);
            owners.sort();
            let tasks = owners
                .iter()
                .filter_map(|id| self.store.with_chat_as_held(id, |chat| chat.title.clone()))
                .collect();
            let candidate = CleanupCandidate {
                worktree: worktree.clone(),
                tasks,
                owners,
                keep,
                head: git(&worktree.top, &["rev-parse", "--verify", "HEAD"])?,
            };
            match mode {
                Cleanup::Preview(items) => {
                    items.push(candidate);
                    return Ok(false);
                }
                Cleanup::Confirm(items) if !items.contains(&candidate) => return Ok(false),
                _ => {}
            }
        }
        log::info!(branch:% = worktree.branch; "deleting the stale worktree on {{branch}}");
        if self.store.has_chat(owner) {
            self.park_worktree(worktree, &top)?;
        } else {
            Self::drop_worktree(worktree, &top)?;
            for id in self.sharers(&worktree.top) {
                self.forget_worktree(&id);
            }
        }
        Ok(true)
    }

    /// Whether a process other than Patchwork, its agents, and the git and `gh` commands it is
    /// running is working in `top`: a terminal's shell, a command an agent left running, an
    /// editor, or a shell elsewhere. Where the system can't tell, whether a terminal's shell is.
    pub(super) fn worked_in(&self, top: &str) -> bool {
        let Some(pids) = running::working_in(Path::new(top)) else {
            return self
                .terminals
                .shells()
                .iter()
                .any(|(_, cwd)| Path::new(cwd).starts_with(top));
        };
        let mut ignored: HashSet<i32> = self
            .runner
            .agent_pids()
            .into_iter()
            .filter_map(|pid| i32::try_from(pid).ok())
            .collect();
        ignored.insert(std::process::id() as i32);
        let commands = source_control::own_commands();
        if !commands.is_empty()
            && let Some(table) = running::Snapshot::read()
        {
            ignored.extend(
                commands
                    .iter()
                    .filter_map(|pid| i32::try_from(*pid).ok())
                    .flat_map(|pid| table.tree(pid))
                    .map(|p| p.pid),
            );
        }
        pids.iter().any(|pid| !ignored.contains(pid))
    }
}

/// Whether `keep` keeps `worktree` as it is: with changes not committed, tracked files changed,
/// or any file, ignored ones too, that its branch doesn't hold. Keeping uncommitted changes also
/// keeps ignored files the project's folder doesn't have as they are, such as an edited `.env`
/// or a local database, which committing before the folder goes would leave out.
fn kept(worktree: &Worktree, keep: KeepWorktrees) -> Result<bool, crate::core::Error> {
    let args: &[&str] = match keep {
        KeepWorktrees::Uncommitted => &["status", "--porcelain"],
        KeepWorktrees::Tracked => &["status", "--porcelain", "--untracked-files=no"],
        KeepWorktrees::AnyFiles => &["status", "--porcelain", "--ignored"],
    };
    if !git(&worktree.top, args)?.trim().is_empty() {
        return Ok(true);
    }
    Ok(keep == KeepWorktrees::Uncommitted && has_ignored_only_here(&worktree.top)?)
}

/// Chunk size for streaming file comparison (two stack buffers = 32 KiB total).
const COMPARE_CHUNK: usize = 16 * 1024;

fn read_chunk(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

/// Returns `true` only when both paths resolve to readable regular files with identical bytes.
/// Any open, metadata, or read error returns `false` so callers treat the file as unique and keep
/// the worktree.
fn files_equal(worktree_path: &Path, main_path: &Path) -> bool {
    let Ok(mut main_file) = File::open(main_path) else {
        return false;
    };
    let Ok(mut wt_file) = File::open(worktree_path) else {
        return false;
    };
    let (Ok(main_meta), Ok(wt_meta)) = (main_file.metadata(), wt_file.metadata()) else {
        return false;
    };
    if !main_meta.is_file() || !wt_meta.is_file() || main_meta.len() != wt_meta.len() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if main_meta.dev() == wt_meta.dev() && main_meta.ino() == wt_meta.ino() {
            return true;
        }
    }
    let mut wt_buf = [0u8; COMPARE_CHUNK];
    let mut main_buf = [0u8; COMPARE_CHUNK];
    loop {
        let (Ok(wt_len), Ok(main_len)) = (
            read_chunk(&mut wt_file, &mut wt_buf),
            read_chunk(&mut main_file, &mut main_buf),
        ) else {
            return false;
        };
        if wt_len != main_len || wt_buf[..wt_len] != main_buf[..main_len] {
            return false;
        }
        if wt_len == 0 {
            return true;
        }
    }
}

fn ignored_only_here_iter<'a>(
    top: &'a str,
    main: &'a str,
    listed: &'a str,
) -> impl Iterator<Item = &'a str> {
    let top = Path::new(top);
    let main = Path::new(main);
    listed
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("!! "))
        .filter(|path| !path.ends_with('/'))
        .filter(move |path| !files_equal(&top.join(path), &main.join(path)))
}

/// Whether the worktree at `top` contains at least one ignored file absent from or differing from
/// its repository's main folder, stopping on the first match.
fn has_ignored_only_here(top: &str) -> Result<bool, crate::core::Error> {
    if ssh::is_remote(top) {
        return Ok(false);
    }
    let Some(main) = main_top(top) else {
        return Ok(false);
    };
    let listed = git(top, &["status", "--porcelain", "--ignored", "-z"])?;
    Ok(ignored_only_here_iter(top, &main, &listed).next().is_some())
}

/// The ignored files of the worktree at `top` that its repository's main folder doesn't have as
/// they are, by path from `top`: files a task made or changed that git doesn't track, such as a
/// `.env` or a database. A folder git ignores whole, such as a build folder, isn't one; nor is a
/// file copied in as the main folder has it. Empty for a worktree on an SSH host.
pub(crate) fn ignored_only_here(top: &str) -> Result<Vec<String>, crate::core::Error> {
    if ssh::is_remote(top) {
        return Ok(Vec::new());
    }
    let Some(main) = main_top(top) else {
        return Ok(Vec::new());
    };
    let listed = git(top, &["status", "--porcelain", "--ignored", "-z"])?;
    Ok(ignored_only_here_iter(top, &main, &listed)
        .map(str::to_owned)
        .collect())
}
