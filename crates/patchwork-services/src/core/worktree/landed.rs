//! Whether a task branch's work reached the project, and the marks the sidebar shows for it.

use std::path::Path;
use std::collections::{HashMap, HashSet};
use crate::core::system::ssh;
use crate::core::chats::Role;
use crate::core::source_control::{self, FileChange, landed};
use crate::core::{Core, Error};
use super::git::{git, git_stdin, in_worktree};
use super::state::{Worktree, WorktreeMark};

/// Deletes `branch` from the repository at `top` when it is there and the default branch
/// already has all of it, even under other commits, as a squash-merged pull request leaves it.
/// Whatever branch the project's folder has checked out doesn't count. Returns whether it was
/// deleted.
pub(super) fn delete_if_landed(top: &str, branch: &str) -> Result<bool, Error> {
    let full = format!("refs/heads/{branch}");
    if git(top, &["rev-parse", "--verify", "-q", &full]).is_err() {
        return Ok(false);
    }
    let landed = source_control::base_ref(top).is_some_and(|base| landed(top, &base, &full));
    if !landed {
        return Ok(false);
    }
    git(top, &["branch", "-q", "-D", "--", branch])?;
    Ok(true)
}

/// How many commits on `worktree`'s branch neither the project's branch, at `project_head`, nor
/// the default branch has, the remote's or the local one. The remote is fetched first, every so
/// often. It is none once the branch has landed: its changes are all on the remote's default
/// branch, even under other commits, as a squash-merged pull request leaves them, or GitHub
/// merged a pull request of it as it is.
pub(super) fn unshipped(worktree: &Worktree, project_head: &str) -> Result<usize, Error> {
    branch_unshipped(&worktree.top, "HEAD", &worktree.branch, project_head)
}

/// Like [`unshipped`], also returning the resolved default base ref so callers that follow with
/// [`Core::landed_on_with`] do not probe remotes and default refs a second time.
pub(super) fn unshipped_with_base(
    worktree: &Worktree,
    project_head: &str,
) -> Result<(usize, Option<String>), Error> {
    let (base, local) = base_refs(&worktree.top, true);
    let commits = branch_unshipped_with_base(
        &worktree.top,
        "HEAD",
        &worktree.branch,
        project_head,
        base.as_deref(),
        local.as_deref(),
        true,
    )?;
    Ok((commits, base))
}

/// The repository top, HEAD, and default branch refs of one project, read once per project
/// during a [`Core::worktree_marks`] sweep.
struct ProjectBase {
    top: String,
    head: String,
    base: Option<String>,
    local_base: Option<String>,
}

/// The remote and local default branch refs for `repo`, fetching the remote first when `fetch` is
/// set.
fn base_refs(repo: &str, fetch: bool) -> (Option<String>, Option<String>) {
    let base = if fetch {
        source_control::fetch_base_ref(repo)
    } else {
        source_control::base_ref(repo)
    };
    let local = base
        .as_deref()
        .and_then(|base| base.split_once('/'))
        .map(|(_, name)| format!("refs/heads/{name}"))
        .filter(|name| git(repo, &["rev-parse", "--verify", "-q", name]).is_ok());
    (base, local)
}

/// [`unshipped`] for commit `rev` of `branch`, in the repository at `repo`, which may be the
/// project's own folder when the branch's worktree has none.
pub(super) fn branch_unshipped(
    repo: &str,
    rev: &str,
    branch: &str,
    project_head: &str,
) -> Result<usize, Error> {
    let (base, local) = base_refs(repo, true);
    branch_unshipped_with_base(
        repo,
        rev,
        branch,
        project_head,
        base.as_deref(),
        local.as_deref(),
        true,
    )
}

/// [`branch_unshipped`] with the project's default branch refs already resolved.
fn branch_unshipped_with_base(
    repo: &str,
    rev: &str,
    branch: &str,
    project_head: &str,
    base: Option<&str>,
    local: Option<&str>,
    check_pr: bool,
) -> Result<usize, Error> {
    let mut args = vec!["rev-list", "--count", rev, "--not", project_head];
    args.extend(base);
    args.extend(local);
    let count = git(repo, &args)?.trim().parse().unwrap_or(0);
    if count > 0 && landed_branch_with_pr(repo, rev, branch, base, check_pr) {
        return Ok(0);
    }
    Ok(count)
}

/// Whether commit `rev` of `branch` has landed on `base`, the default branch: its changes are
/// all there, or GitHub merged a pull request of it as it is.
pub(super) fn landed_branch(repo: &str, rev: &str, branch: &str, base: Option<&str>) -> bool {
    landed_branch_with_pr(repo, rev, branch, base, true)
}

fn landed_branch_with_pr(
    repo: &str,
    rev: &str,
    branch: &str,
    base: Option<&str>,
    check_pr: bool,
) -> bool {
    base.is_some_and(|base| landed(repo, base, rev))
        || if check_pr {
            source_control::pr_merged(repo, branch, rev)
        } else {
            source_control::pr_merged_cached(repo, branch, rev)
        }
}

/// The mark of a worktree whose branch has `unshipped` commits of its own.
fn mark_for(unshipped: usize) -> WorktreeMark {
    if unshipped > 0 {
        WorktreeMark::Unmerged
    } else {
        WorktreeMark::Clean
    }
}

/// The most changed files the check for changes already landed compares.
const LANDED_MAX: usize = 50;

/// Whether `path` can be passed verbatim to line-delimited git stdin commands (`hash-object
/// --stdin-paths` and `cat-file --batch-check`) without quoting or newline ambiguity.
fn safe_stdin_path(path: &str) -> bool {
    !path.is_empty() && !path.contains(['\n', '\r']) && !path.starts_with('"')
}

/// The first of `candidates`, as (name, commit), whose files match each of `changes`, named from
/// the worktree's top, as the worktree has it. Files are hashed without the repository's
/// filters, which it controls; a filtered file then fails to match, and nothing is cleaned up.
fn changes_on(
    worktree: &Worktree,
    changes: &[FileChange],
    candidates: Vec<(String, String)>,
) -> Option<(String, String)> {
    if changes.is_empty() || changes.len() > LANDED_MAX {
        return None;
    }
    // A rename's old path and a conflict can't be told apart this way; bail out before running git.
    if !changes.iter().all(|c| {
        matches!(
            c.status.as_str(),
            "deleted" | "modified" | "added" | "untracked"
        )
    }) {
        return None;
    }
    if changes.iter().all(|c| safe_stdin_path(&c.path)) {
        return changes_on_batched(worktree, changes, candidates);
    }
    let matches = |rev: &str, change: &FileChange| -> bool {
        let at = format!("{rev}:{}", change.path);
        match change.status.as_str() {
            "deleted" => git(&worktree.top, &["cat-file", "-e", &at]).is_err(),
            "modified" | "added" | "untracked" => {
                let ours = git(
                    &worktree.top,
                    &["hash-object", "--no-filters", "--", &change.path],
                );
                let theirs = git(&worktree.top, &["rev-parse", "--verify", "-q", &at]);
                matches!((ours, theirs), (Ok(a), Ok(b)) if a.trim() == b.trim())
            }
            _ => false,
        }
    };
    candidates
        .into_iter()
        .find(|(_, rev)| changes.iter().all(|change| matches(rev, change)))
}

/// Batched implementation of [`changes_on`]: hashes all working-tree files once via
/// `git hash-object --no-filters --stdin-paths` and checks every `<rev>:<path>` per candidate in
/// a single `git cat-file --batch-check` call.
fn changes_on_batched(
    worktree: &Worktree,
    changes: &[FileChange],
    candidates: Vec<(String, String)>,
) -> Option<(String, String)> {
    let mut present_indices = Vec::new();
    let mut paths_stdin = String::new();
    for (idx, change) in changes.iter().enumerate() {
        if change.status != "deleted" {
            present_indices.push(idx);
            paths_stdin.push_str(&change.path);
            paths_stdin.push('\n');
        }
    }
    let mut ours: Vec<Option<String>> = vec![None; changes.len()];
    if !present_indices.is_empty() {
        let hashed = git_stdin(
            &worktree.top,
            &["hash-object", "--no-filters", "--stdin-paths"],
            paths_stdin.as_bytes(),
        )
        .ok()?;
        let oids: Vec<&str> = hashed.lines().map(str::trim).collect();
        if oids.len() != present_indices.len() {
            return None;
        }
        for (idx, oid) in present_indices.into_iter().zip(oids) {
            ours[idx] = Some(oid.to_owned());
        }
    }
    candidates.into_iter().find(|(_, rev)| {
        let mut specs = String::new();
        for change in changes {
            specs.push_str(rev);
            specs.push(':');
            specs.push_str(&change.path);
            specs.push('\n');
        }
        let Ok(out) = git_stdin(
            &worktree.top,
            &["cat-file", "--batch-check=ok %(objectname)"],
            specs.as_bytes(),
        ) else {
            return false;
        };
        let lines: Vec<&str> = out.lines().collect();
        if lines.len() != changes.len() {
            return false;
        }
        changes
            .iter()
            .zip(ours.iter())
            .zip(lines)
            .all(|((change, our_oid), line)| match our_oid.as_deref() {
                None => line == format!("{rev}:{} missing", change.path),
                Some(our_oid) => line.strip_prefix("ok ").is_some_and(|oid| oid == our_oid),
            })
    })
}

impl Core {
    /// The branch, the project's or the remote's default, that has every file `worktree`
    /// changed as it has them, with the commit to reset to. `head` is the project's HEAD.
    pub(super) fn landed_on(
        worktree: &Worktree,
        project: &str,
        head: &str,
    ) -> Result<Option<(String, String)>, Error> {
        let project_branch = source_control::git_branch(project);
        let base_ref = source_control::base_ref(&worktree.top);
        Self::landed_on_with(
            worktree,
            project_branch.as_deref(),
            head,
            base_ref.as_deref(),
            None,
        )
    }

    /// Like [`Self::landed_on`], reusing already-resolved `project_branch`, `base_ref`, and
    /// whole-worktree `top_changes` (only when the caller already scanned `worktree.top`).
    pub(super) fn landed_on_with(
        worktree: &Worktree,
        project_branch: Option<&str>,
        head: &str,
        base_ref: Option<&str>,
        top_changes: Option<&[FileChange]>,
    ) -> Result<Option<(String, String)>, Error> {
        let owned_changes;
        let changes = if let Some(changes) = top_changes {
            changes
        } else {
            // Every change in the worktree, also those outside the project's folder in it.
            owned_changes = source_control::git_changes(&worktree.top)?;
            &owned_changes
        };
        let mut candidates = vec![(
            project_branch.unwrap_or("the project's HEAD").to_owned(),
            head.to_owned(),
        )];
        if let Some(base) = base_ref
            && let Ok(rev) = git(&worktree.top, &["rev-parse", "--verify", "-q", base])
        {
            candidates.push((base.to_owned(), rev.trim().to_owned()));
        }
        Ok(changes_on(worktree, changes, candidates))
    }

    /// Monotonic version bumped whenever a `worktree:` or `worktree-failed:` state entry changes.
    #[must_use]
    pub fn worktree_state_version(&self) -> u64 {
        self.store.worktree_state_version()
    }

    /// Every chat id that currently has a persisted `worktree:*` record.
    #[must_use]
    pub fn worktree_record_chat_ids(&self) -> HashSet<String> {
        self.store
            .state_keys("worktree:")
            .into_iter()
            .filter_map(|key| key.strip_prefix("worktree:").map(str::to_owned))
            .collect()
    }

    /// What each task worktree has, by task id: work not merged yet, a branch other than its
    /// own, or nothing at all. A worktree whose folder a cleanup removed is marked by its
    /// branch. A worktree tasks share is marked on the first of them only. It runs git in each
    /// worktree, so it belongs off the UI thread.
    #[must_use]
    pub fn worktree_marks(&self) -> HashMap<String, WorktreeMark> {
        self.read_worktree_marks(true, false)
    }

    /// Like [`Self::worktree_marks`], refreshing only busy unarchived worktrees against locally
    /// cached remote-tracking refs and cached PR merge results without running `git fetch` or
    /// `gh`. Used by frequent polls while a turn is running so idle worktrees and remote fetches
    /// wait for focus, turn changes, or the periodic refresh.
    #[must_use]
    pub fn worktree_marks_local(&self) -> HashMap<String, WorktreeMark> {
        self.read_worktree_marks(false, true)
    }

    /// Refreshes sidebar worktree marks locally (without `git fetch` or `gh`) for only the
    /// worktrees shared by any chat in `chat_ids` or belonging to a project in `project_ids`.
    ///
    /// Returns `(owner_chat_id, mark)` for each matched worktree with an unarchived owner, where
    /// `None` clears any previously cached mark.
    #[must_use]
    pub fn worktree_marks_for_targets(
        &self,
        chat_ids: &HashSet<String>,
        project_ids: &HashSet<String>,
    ) -> Vec<(String, Option<WorktreeMark>)> {
        if chat_ids.is_empty() && project_ids.is_empty() {
            return Vec::new();
        }
        let mut updates = Vec::new();
        let mut seen = HashSet::new();
        let mut projects: HashMap<String, Option<ProjectBase>> = HashMap::new();
        let snapshot = self.worktree_records_by_top();
        for (_, record) in &snapshot.records {
            if !seen.insert(record.top.as_str()) {
                continue;
            }
            let Some(sharers) = snapshot.by_top.get(&record.top) else {
                continue;
            };
            let Some(owner) = self.unarchived_mark_owner_among(sharers) else {
                continue;
            };
            let matches_chat = sharers.iter().any(|id| chat_ids.contains(id));
            let matches_project = !matches_chat
                && !project_ids.is_empty()
                && self
                    .store
                    .with_chat_as_held(&owner, |c| {
                        c.project_id
                            .as_deref()
                            .is_some_and(|pid| project_ids.contains(pid))
                    })
                    .unwrap_or(false);
            if !matches_chat && !matches_project {
                continue;
            }
            let mark = if record.parked {
                self.parked_mark(&owner, record, &mut projects, false)
            } else if self.owns(record) && Path::new(&record.top).is_dir() {
                self.live_mark(&owner, record, &mut projects, false)
            } else {
                None
            };
            updates.push((owner, mark));
        }
        updates
    }

    fn read_worktree_marks(&self, fetch: bool, only_busy: bool) -> HashMap<String, WorktreeMark> {
        let mut marks = HashMap::new();
        let mut seen = HashSet::new();
        let mut projects: HashMap<String, Option<ProjectBase>> = HashMap::new();
        let snapshot = self.worktree_records_by_top();
        let busy_chats = only_busy.then(|| self.busy_worktree_chat_ids());
        let record_ids: HashSet<&str> =
            snapshot.records.iter().map(|(id, _)| id.as_str()).collect();
        for (_, record) in &snapshot.records {
            if !seen.insert(record.top.as_str()) {
                continue;
            }
            let Some(sharers) = snapshot.by_top.get(&record.top) else {
                continue;
            };
            if let Some(busy) = &busy_chats
                && !sharers.iter().any(|id| busy.contains(id))
            {
                continue;
            }
            let Some(owner) = self.unarchived_mark_owner_among(sharers) else {
                continue;
            };
            let mark = if record.parked {
                self.parked_mark(&owner, record, &mut projects, fetch)
            } else if self.owns(record) && Path::new(&record.top).is_dir() {
                self.live_mark(&owner, record, &mut projects, fetch)
            } else {
                None
            };
            if let Some(mark) = mark {
                marks.insert(owner, mark);
            }
        }
        if !only_busy {
            self.mark_unstarted(&mut marks, &projects, &record_ids);
        }
        marks
    }

    /// Resolves and caches the repository top, HEAD, and default branch refs of task `owner`'s
    /// project once per project during a marks sweep.
    fn project_base<'a>(
        &self,
        owner: &str,
        projects: &'a mut HashMap<String, Option<ProjectBase>>,
        fetch: bool,
    ) -> Option<&'a ProjectBase> {
        let project_id = self
            .store
            .with_chat_as_held(owner, |c| c.project_id.clone())
            .flatten()?;
        projects
            .entry(project_id)
            .or_insert_with_key(|id| {
                let project = self.project_root(id).ok()?;
                if ssh::is_remote(&project) {
                    return None;
                }
                let rev = git(&project, &["rev-parse", "--show-toplevel", "HEAD"]).ok()?;
                let mut lines = rev.lines().map(str::trim);
                let top = lines.next().filter(|s| !s.is_empty())?.to_owned();
                let head = lines.next().filter(|s| !s.is_empty())?.to_owned();
                let (base, local_base) = base_refs(&top, fetch);
                Some(ProjectBase {
                    top,
                    head,
                    base,
                    local_base,
                })
            })
            .as_ref()
    }

    /// The mark of `worktree`, whose folder is there, as task `owner`'s.
    fn live_mark(
        &self,
        owner: &str,
        worktree: &Worktree,
        projects: &mut HashMap<String, Option<ProjectBase>>,
        fetch: bool,
    ) -> Option<WorktreeMark> {
        let mut branch_head: Option<&str> = None;
        let mut dirty = false;
        let status = in_worktree(worktree, &["status", "--porcelain=v2", "--branch", "-z"]).ok();
        if let Some(out) = status.as_deref() {
            let mut entries = out.split('\0');
            while let Some(entry) = entries.next() {
                if entry.is_empty() {
                    continue;
                }
                if let Some(head) = entry.strip_prefix("# branch.head ") {
                    branch_head = Some(head);
                } else if !entry.starts_with('#') {
                    dirty = true;
                    if entry.starts_with("2 ") {
                        let _ = entries.next();
                    }
                    break;
                }
            }
        }
        if let Some(head) = branch_head
            && head != worktree.branch
        {
            return Some(WorktreeMark::OffBranch);
        }
        if dirty {
            return Some(WorktreeMark::Unmerged);
        }
        let project = self.project_base(owner, projects, fetch)?;
        let count = branch_unshipped_with_base(
            &worktree.top,
            "HEAD",
            &worktree.branch,
            &project.head,
            project.base.as_deref(),
            project.local_base.as_deref(),
            fetch,
        )
        .ok()?;
        Some(mark_for(count))
    }

    /// The mark of `worktree`, whose folder a cleanup removed, from its branch in task `owner`'s
    /// project. None for a project on another machine.
    fn parked_mark(
        &self,
        owner: &str,
        worktree: &Worktree,
        projects: &mut HashMap<String, Option<ProjectBase>>,
        fetch: bool,
    ) -> Option<WorktreeMark> {
        let project = self.project_base(owner, projects, fetch)?;
        let branch = format!("refs/heads/{}", worktree.branch);
        let count = branch_unshipped_with_base(
            &project.top,
            &branch,
            &worktree.branch,
            &project.head,
            project.base.as_deref(),
            project.local_base.as_deref(),
            fetch,
        )
        .ok()?;
        Some(mark_for(count))
    }

    /// Marks clean each task whose first turn hasn't run yet and will make its worktree, so it
    /// shows the mark before it has one.
    fn mark_unstarted(
        &self,
        marks: &mut HashMap<String, WorktreeMark>,
        project_bases: &HashMap<String, Option<ProjectBase>>,
        record_ids: &HashSet<&str>,
    ) {
        let worktree_projects: HashMap<String, String> = self.store.with_settings(|settings| {
            settings
                .projects
                .iter()
                .filter(|p| settings.uses_worktree(&p.id))
                .map(|p| (p.id.clone(), p.path.clone()))
                .collect()
        });
        if worktree_projects.is_empty() {
            return;
        }
        let failed_ids: HashSet<String> = self
            .store
            .state_entries("worktree-failed:")
            .into_iter()
            .filter_map(|(key, _)| key.strip_prefix("worktree-failed:").map(str::to_owned))
            .collect();
        let dispatchers: HashSet<String> = self.dispatchers().into_iter().collect();
        let hidden: HashSet<String> = self.background_chats().into_iter().collect();
        let candidates: Vec<(String, String)> = self.store.with_chats(|chats| {
            chats
                .iter()
                .filter_map(|chat| {
                    let project_id = chat.project_id.as_deref()?;
                    if !worktree_projects.contains_key(project_id)
                        || marks.contains_key(&chat.id)
                        || chat.archived_at.is_some()
                        || chat.parent.is_some()
                        || chat.session_id.is_some()
                        || chat.messages.iter().any(|m| m.role == Role::Assistant)
                        || record_ids.contains(chat.id.as_str())
                        || failed_ids.contains(&chat.id)
                        || dispatchers.contains(&chat.id)
                        || hidden.contains(&chat.id)
                    {
                        return None;
                    }
                    Some((chat.id.clone(), project_id.to_owned()))
                })
                .collect()
        });
        let mut repos: HashMap<String, bool> = HashMap::new();
        for (chat_id, project_id) in candidates {
            let Some(path) = worktree_projects.get(&project_id) else {
                continue;
            };
            let repo = *repos.entry(path.clone()).or_insert_with(|| {
                !ssh::is_remote(path)
                    && !self.is_worktree_project(path)
                    && match project_bases.get(&project_id) {
                        Some(cached) => cached.is_some(),
                        None => git(path, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok(),
                    }
            });
            if repo {
                marks.insert(chat_id, WorktreeMark::Clean);
            }
        }
    }
}
