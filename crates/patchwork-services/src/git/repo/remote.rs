//! The remote side of a repository: sync state, pushing, and pull requests through `gh`.

use crate::platform::Error;
use crate::platform::Locked;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::git::model::{GitSyncState, PullRequest};

use super::commits::truncated;
use super::operation::{operation_and_prepared_paths, read_prepared_message};
use super::run::{NETWORK_LIMIT, git, git_branch, git_raw, git_succeeds, has_head, output_within};
use super::sync::push_remotes;

/// The remote to push to: `origin`, else the first one that takes pushes. None in a repository
/// without one.
fn push_remote(root: &str) -> Option<String> {
    push_remotes(root).into_iter().next()
}

/// Resolves the default branch name and whether its remote tracking ref exists in one targeted
/// `git for-each-ref` pass.
fn probe_default_branch(root: &str, remote: Option<&str>) -> Option<(String, bool)> {
    let mut refs = Vec::with_capacity(5);
    let remote_head = remote.map(|r| format!("refs/remotes/{r}/HEAD"));
    let remote_main = remote.map(|r| format!("refs/remotes/{r}/main"));
    let remote_master = remote.map(|r| format!("refs/remotes/{r}/master"));
    if let Some(ref head) = remote_head {
        refs.push(head.as_str());
    }
    if let Some(ref main) = remote_main {
        refs.push(main.as_str());
    }
    if let Some(ref master) = remote_master {
        refs.push(master.as_str());
    }
    refs.push("refs/heads/main");
    refs.push("refs/heads/master");

    let mut args = vec!["for-each-ref", "--format=%(refname)%09%(symref)"];
    args.extend_from_slice(&refs);
    let out = git(root, &args).ok()?;

    let mut head_target: Option<String> = None;
    let mut has_remote_main = false;
    let mut has_remote_master = false;
    let mut has_local_main = false;
    let mut has_local_master = false;

    for line in out.lines() {
        let (name, symref) = line.split_once('\t').unwrap_or((line, ""));
        if remote_head.as_deref() == Some(name)
            && let Some(r) = remote
            && let Some(branch) = symref
                .strip_prefix(&format!("refs/remotes/{r}/"))
                .filter(|b| !b.is_empty())
        {
            head_target = Some(branch.to_string());
        } else if remote_main.as_deref() == Some(name) {
            has_remote_main = true;
        } else if remote_master.as_deref() == Some(name) {
            has_remote_master = true;
        } else if name == "refs/heads/main" {
            has_local_main = true;
        } else if name == "refs/heads/master" {
            has_local_master = true;
        }
    }

    if let Some(branch) = head_target {
        return Some((branch, true));
    }
    if has_remote_main {
        return Some(("main".to_string(), true));
    }
    if has_local_main {
        return Some(("main".to_string(), false));
    }
    if has_remote_master {
        return Some(("master".to_string(), true));
    }
    if has_local_master {
        return Some(("master".to_string(), false));
    }
    None
}

/// The branch pull requests go into: the remote's HEAD, else `main` or `master`.
fn default_branch(root: &str, remote: Option<&str>) -> Option<String> {
    probe_default_branch(root, remote).map(|(branch, _)| branch)
}

/// The default branch to compare the checked-out one with: its remote branch when that was
/// fetched, else the local one. None when there is no telling which it is.
#[must_use]
pub fn base_ref(root: &str) -> Option<String> {
    let remote = push_remote(root);
    base_ref_of(root, remote.as_deref())
}

/// [`fetch_remote`] then [`base_ref`], reading the repository's remotes once for both.
#[must_use]
pub fn fetch_base_ref(root: &str) -> Option<String> {
    let remote = push_remote(root);
    if let Some(remote) = remote.as_deref() {
        fetch_from(root, remote);
    }
    base_ref_of(root, remote.as_deref())
}

/// Formats the default branch ref from [`probe_default_branch`] without a second git probe.
fn format_base_ref(remote: Option<&str>, base: String, has_remote_ref: bool) -> String {
    if has_remote_ref && let Some(r) = remote {
        format!("{r}/{base}")
    } else {
        base
    }
}

/// [`base_ref`] with `remote`, the one pushed to, already known.
fn base_ref_of(root: &str, remote: Option<&str>) -> Option<String> {
    let (base, has_remote_ref) = probe_default_branch(root, remote)?;
    Some(format_base_ref(remote, base, has_remote_ref))
}

/// How long after a fetch of a repository's remote the next one is due.
const FETCH_EVERY: Duration = Duration::from_secs(15);

/// How long after a failed fetch the next try waits. It doubles with each failure in a row, up
/// to [`FETCH_RETRY_MAX`].
const FETCH_RETRY: Duration = Duration::from_secs(30);
const FETCH_RETRY_MAX: Duration = Duration::from_secs(15 * 60);

/// When each repository's remote, keyed by git folder and remote, may be fetched next, and how
/// many fetches of it failed in a row.
static FETCHES: Mutex<Vec<(String, Instant, u32)>> = Mutex::new(Vec::new());

/// The settings for a git command nobody watches in the repository at `root`, so ssh fails
/// rather than ask for a passphrase or a new host's key, unless the user picked the ssh command
/// git runs.
#[must_use]
pub fn unattended_ssh(root: &str) -> Vec<&'static str> {
    // One the user started and waits on asks them in the app instead.
    if super::askpass::may_ask(root)
        || crate::platform::login_var("GIT_SSH_COMMAND").is_some()
        || crate::platform::login_var("GIT_SSH").is_some()
        || git(root, &["config", "--get", "core.sshCommand"]).is_ok()
    {
        return Vec::new();
    }
    vec!["-c", "core.sshCommand=ssh -o BatchMode=yes"]
}

/// Fetches the remote of the repository at `root`, so comparisons read what the remote has.
///
/// A repository is fetched at most every 15 seconds, however many worktrees ask, and a failed
/// fetch waits longer each time before the next try. Callers that arrive while a fetch runs read
/// the refs as they are. Returns whether a fetch actually ran and succeeded.
#[must_use]
pub fn fetch_remote(root: &str) -> bool {
    push_remote(root).is_some_and(|remote| fetch_from(root, &remote))
}

/// [`fetch_remote`] from `remote`. Returns whether the fetch ran and succeeded.
fn fetch_from(root: &str, remote: &str) -> bool {
    let Ok(common) = git(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    ) else {
        return false;
    };
    let key = format!("{}\n{remote}", common.trim());
    let now = Instant::now();
    let failures = {
        let mut fetches = FETCHES.locked();
        // Held until the fetch ends, so a caller meanwhile doesn't start another.
        let held = now + FETCH_RETRY_MAX;
        if let Some(entry) = fetches.iter_mut().find(|(k, ..)| *k == key) {
            if now < entry.1 {
                return false;
            }
            entry.1 = held;
            entry.2
        } else {
            fetches.push((key.clone(), held, 0));
            0
        }
    };
    let mut args = unattended_ssh(root);
    // Pruned, so a branch the remote deleted, as a merged pull request's is, stops counting as
    // pushed.
    args.extend([
        "fetch",
        "--quiet",
        "--prune",
        "--no-tags",
        "--no-auto-gc",
        "--no-write-fetch-head",
        "--",
        remote,
    ]);
    let result = git(root, &args);
    let succeeded = result.is_ok();
    let (wait, failures) = match result {
        Ok(_) => {
            remember_default_branch(root, remote);
            (FETCH_EVERY, 0)
        }
        Err(e) => {
            log::warn!(error:% = e; "could not fetch the project's remote: {{error}}");
            let wait = FETCH_RETRY
                .saturating_mul(2u32.saturating_pow(failures))
                .min(FETCH_RETRY_MAX);
            (wait, failures.saturating_add(1))
        }
    };
    let mut fetches = FETCHES.locked();
    if let Some(entry) = fetches.iter_mut().find(|(k, ..)| *k == key) {
        entry.1 = Instant::now() + wait;
        entry.2 = failures;
    }
    succeeded
}

/// Asks `remote` which branch is its default, once, when the clone doesn't know: a repository
/// added with `git remote add` has no `<remote>/HEAD`, and guessing `main` or `master` gets a
/// default such as `develop` wrong.
fn remember_default_branch(root: &str, remote: &str) {
    let head = format!("refs/remotes/{remote}/HEAD");
    if git_succeeds(root, &["symbolic-ref", "-q", &head]) {
        return;
    }
    if let Err(e) = git(root, &["remote", "set-head", remote, "--auto"]) {
        log::warn!(error:% = e; "could not learn the remote's default branch: {{error}}");
    }
}

/// Whether everything `head` changed is already on `base`, even under a squash-merge.
///
/// Checks whether merging `head` into `base` leaves `base`'s files as they are, or did at one of
/// `base`'s recent commits, since later commits may have changed the same lines again.
#[must_use]
pub fn landed(root: &str, base: &str, head: &str) -> bool {
    let Some((base_oid, head_oid, base_tree)) = resolve_landed_refs(root, base, head) else {
        return false;
    };
    match merges_to_itself(root, &base_oid, &head_oid, Some(&base_tree)) {
        Some(true) => true,
        Some(false) => landed_earlier(root, &base_oid, &head_oid),
        None => false,
    }
}

/// Whether `s` is a full SHA-1 or SHA-256 git object ID.
fn is_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Resolves `base` and `head` to full commit OIDs plus `base`'s root tree OID in one `git
/// rev-parse` call, returning `None` if either ref is invalid or git fails.
fn resolve_landed_refs(root: &str, base: &str, head: &str) -> Option<(String, String, String)> {
    if base.is_empty() || head.is_empty() || base.starts_with('-') || head.starts_with('-') {
        return None;
    }
    let out = git(
        root,
        &[
            "rev-parse",
            &format!("{base}^{{commit}}"),
            &format!("{head}^{{commit}}"),
            &format!("{base}^{{tree}}"),
            "--",
        ],
    )
    .ok()?;
    let mut lines = out.lines().map(str::trim);
    let base_oid = lines.next().filter(|s| is_oid(s))?;
    let head_oid = lines.next().filter(|s| is_oid(s))?;
    let base_tree = lines.next().filter(|s| is_oid(s))?;
    if lines.next() != Some("--") || lines.next().is_some() {
        return None;
    }
    Some((
        base_oid.to_owned(),
        head_oid.to_owned(),
        base_tree.to_owned(),
    ))
}

/// One cached result for a `(root, base_oid, head_oid)` commit pair.
type LandedAnswer = (PathBuf, String, String, bool);

/// What [`merges_to_itself`] found, by repository root and resolved commit OIDs, so repeated
/// polls do not re-run `git merge-tree` when neither commit moved.
static MERGES_TO_ITSELF: Mutex<Vec<LandedAnswer>> = Mutex::new(Vec::new());

/// Looks up a cached answer for `(root, base_oid, head_oid)`.
fn cached_landed(
    cache: &Mutex<Vec<LandedAnswer>>,
    root: &str,
    base_oid: &str,
    head_oid: &str,
) -> Option<bool> {
    let root = Path::new(root);
    cache
        .locked()
        .iter()
        .find(|(r, b, h, _)| r.as_path() == root && b == base_oid && h == head_oid)
        .map(|(_, _, _, found)| *found)
}

/// Stores a confirmed answer for `(root, base_oid, head_oid)` within the [`LANDED_KEPT`] cap.
fn remember_landed(
    cache: &Mutex<Vec<LandedAnswer>>,
    root: &str,
    base_oid: &str,
    head_oid: &str,
    found: bool,
) {
    let root = Path::new(root);
    let mut entries = cache.locked();
    if let Some((_, _, _, existing)) = entries
        .iter_mut()
        .find(|(r, b, h, _)| r.as_path() == root && b == base_oid && h == head_oid)
    {
        *existing = found;
        return;
    }
    if entries.len() >= LANDED_KEPT {
        entries.clear();
    }
    entries.push((
        root.to_path_buf(),
        base_oid.to_owned(),
        head_oid.to_owned(),
        found,
    ));
}

/// Whether merging `head_oid` into `base_oid` would leave `base_oid`'s files as they are.
///
/// Returns `None` on any git error so transient failures or unsupported git versions are never
/// cached.
fn merges_to_itself(
    root: &str,
    base_oid: &str,
    head_oid: &str,
    base_tree: Option<&str>,
) -> Option<bool> {
    if let Some(found) = cached_landed(&MERGES_TO_ITSELF, root, base_oid, head_oid) {
        return Some(found);
    }
    let out = git_raw(
        root,
        &[
            "merge-tree",
            "--write-tree",
            "--no-messages",
            base_oid,
            head_oid,
        ],
    )
    .ok()?;
    let found = match out.status.code() {
        Some(0) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let merged_tree = stdout.lines().next().map(str::trim).filter(|s| is_oid(s))?;
            if let Some(base_tree) = base_tree {
                merged_tree == base_tree
            } else {
                let tree = git(root, &["rev-parse", &format!("{base_oid}^{{tree}}")]).ok()?;
                let tree = tree.trim();
                if !is_oid(tree) {
                    return None;
                }
                merged_tree == tree
            }
        }
        Some(1) => {
            // `git merge-tree --write-tree` exits 1 for conflicts with the resulting tree OID on
            // the first line of stdout; other exit-1 errors leave stdout empty and must not be
            // cached.
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout.lines().next().map(str::trim).filter(|s| is_oid(s))?;
            false
        }
        _ => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if stderr.contains("unknown option") {
                // `merge-tree --write-tree` came in git 2.38; older git can't tell a squash-merge.
                static TOLD: std::sync::Once = std::sync::Once::new();
                TOLD.call_once(|| {
                    log::warn!(error:% = stderr.trim(); "this git is too old to tell squash-merged branches (it needs 2.38 or newer): {{error}}");
                });
            }
            return None;
        }
    };
    remember_landed(&MERGES_TO_ITSELF, root, base_oid, head_oid, found);
    Some(found)
}

/// How many of `base`'s commits since `head` branched off, among those touching its files,
/// [`landed_earlier`] tries, newest first.
const LANDED_SCAN: usize = 30;

/// What [`landed_earlier`] found, by repository root and resolved commit OIDs, since the sidebar
/// asks often and commits never change.
static LANDED_EARLIER: Mutex<Vec<LandedAnswer>> = Mutex::new(Vec::new());

/// How many answers [`MERGES_TO_ITSELF`] and [`LANDED_EARLIER`] each keep.
const LANDED_KEPT: usize = 256;

/// Whether `head_oid` had landed on one of `base_oid`'s commits since it branched off that touch
/// the files it changed.
fn landed_earlier(root: &str, base_oid: &str, head_oid: &str) -> bool {
    if let Some(found) = cached_landed(&LANDED_EARLIER, root, base_oid, head_oid) {
        return found;
    }
    let Some(found) = (|| {
        let fork = git(root, &["merge-base", base_oid, head_oid]).ok()?;
        let fork = fork.trim();
        if !is_oid(fork) {
            return None;
        }
        let files = git(root, &["diff", "--name-only", fork, head_oid]).ok()?;
        let range = format!("{fork}..{base_oid}");
        let max = LANDED_SCAN.to_string();
        let mut args = vec![
            "rev-list",
            "--first-parent",
            "--max-count",
            &max,
            &range,
            "--",
        ];
        args.extend(files.lines().filter(|f| !f.is_empty()));
        let candidates = git(root, &args).ok()?;
        let mut had_error = false;
        for line in candidates.lines() {
            let candidate = line.trim();
            if candidate.is_empty() {
                continue;
            }
            if !is_oid(candidate) {
                return None;
            }
            match merges_to_itself(root, candidate, head_oid, None) {
                Some(true) => return Some(true),
                Some(false) => {}
                None => had_error = true,
            }
        }
        if had_error { None } else { Some(false) }
    })() else {
        return false;
    };
    remember_landed(&LANDED_EARLIER, root, base_oid, head_oid, found);
    found
}

/// How long [`pr_merged`] trusts a "no" before asking GitHub again.
const MERGED_RECHECK: Duration = Duration::from_secs(10 * 60);

/// One answer of [`pr_merged`]: the repository, branch and commit, whether it was merged, and
/// when it asked.
type MergedAnswer = (String, String, String, bool, Instant);

/// What [`pr_merged`] found.
static PR_MERGED: Mutex<Vec<MergedAnswer>> = Mutex::new(Vec::new());

/// Whether a pull request from `branch` was already observed as merged into the default branch at
/// `rev` in the in-memory cache, without running `gh`.
#[must_use]
pub fn pr_merged_cached(root: &str, branch: &str, rev: &str) -> bool {
    let cached_heads: Vec<String> = {
        let cache = PR_MERGED.locked();
        cache
            .iter()
            .filter(|(r, b, _, merged, _)| *merged && r == root && b == branch)
            .map(|(_, _, h, _, _)| h.clone())
            .collect()
    };
    if cached_heads.is_empty() {
        return false;
    }
    let Ok(head) = git(root, &["rev-parse", "--verify", "-q", rev]) else {
        return false;
    };
    let head = head.trim();
    cached_heads.iter().any(|h| h == head)
}

/// Whether a pull request from `branch` was merged into the default branch at `rev`.
///
/// Queries `gh` for `root`. A PR merged into another branch (such as a stacked base) does not
/// count. Positive answers are cached; negative or failed lookups retry after a delay.
#[must_use]
pub fn pr_merged(root: &str, branch: &str, rev: &str) -> bool {
    let Ok(head) = git(root, &["rev-parse", "--verify", "-q", rev]) else {
        return false;
    };
    let head = head.trim().to_owned();
    let found = |cache: &[MergedAnswer]| {
        cache
            .iter()
            .find(|(r, b, h, _, _)| r == root && b == branch && *h == head)
            .map(|(_, _, _, merged, at)| (*merged, *at))
    };
    let known = found(&PR_MERGED.locked());
    match known {
        Some((true, _)) => return true,
        Some((false, at)) if at.elapsed() < MERGED_RECHECK => return false,
        _ => {}
    }
    let Some(remote) = push_remote(root) else {
        return false;
    };
    let Some(base) = default_branch(root, Some(&remote)) else {
        return false;
    };
    let merged = gh(
        root,
        &[
            "pr",
            "list",
            "--head",
            branch,
            "--state",
            "merged",
            "--json",
            "headRefOid,baseRefName",
            "--limit",
            "20",
        ],
    )
    .ok()
    .and_then(|out| serde_json::from_str::<Vec<serde_json::Value>>(&out).ok())
    .is_some_and(|prs| {
        prs.iter().any(|pr| {
            pr["headRefOid"].as_str() == Some(&head) && pr["baseRefName"].as_str() == Some(&base)
        })
    });
    let mut cache = PR_MERGED.locked();
    cache.retain(|(r, b, h, _, _)| !(r == root && b == branch && *h == head));
    if cache.len() >= LANDED_KEPT {
        cache.clear();
    }
    cache.push((
        root.to_owned(),
        branch.to_owned(),
        head,
        merged,
        Instant::now(),
    ));
    merged
}

fn rev_count(root: &str, args: &[&str]) -> u32 {
    let mut full = vec!["rev-list", "--count"];
    full.extend(args);
    git(root, &full)
        .ok()
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
}

/// How long an open pull request lookup stays cached for the same `(root, branch, upstream_oid)`.
const PR_CACHE_TTL: Duration = Duration::from_secs(30);
const PR_CACHE_MAX: usize = 64;

struct OpenPrCacheEntry {
    root: String,
    branch: String,
    upstream_oid: String,
    at: Instant,
    pr: Option<PullRequest>,
}

/// Cached open pull request lookups, keyed by `(root, branch, upstream_oid)`.
static OPEN_PRS: Mutex<Vec<OpenPrCacheEntry>> = Mutex::new(Vec::new());

/// Drops any cached open pull request lookup for `root`, e.g. after pushing or opening a PR.
pub(super) fn invalidate_open_pr_cache(root: &str) {
    OPEN_PRS.locked().retain(|entry| entry.root != root);
}

/// Where the branch stands against its remote, and what git stopped in the middle of.
///
/// Asks `gh` for an open pull request only on a pushed branch other than the default one, since
/// that call goes over the network.
#[must_use]
pub fn git_sync_state(root: &str) -> GitSyncState {
    git_sync_state_with(root, true, false)
}

/// Like [`git_sync_state`], controlling whether `gh` is queried for an open pull request
/// (`query_pr`) and whether to bypass the short PR cache (`force_pr`, e.g. on explicit Refresh).
#[must_use]
pub fn git_sync_state_with(root: &str, query_pr: bool, force_pr: bool) -> GitSyncState {
    let (operation, prepared_paths) = operation_and_prepared_paths(root);
    let remotes = push_remotes(root);
    let Some(branch) = git_branch(root).filter(|b| b != "HEAD") else {
        // A rebase runs with no branch checked out.
        return GitSyncState {
            operation,
            has_remote: !remotes.is_empty(),
            remotes,
            ..GitSyncState::default()
        };
    };
    let remote = remotes.first().cloned();
    let default_probe = probe_default_branch(root, remote.as_deref());
    let default_branch = default_probe.as_ref().map(|(base, _)| base.clone());
    let default_base_ref = default_probe
        .map(|(base, has_remote_ref)| format_base_ref(remote.as_deref(), base, has_remote_ref));
    let upstream_oid = git(root, &["rev-parse", "--verify", "-q", "@{u}"])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let has_upstream = upstream_oid.is_some();
    let mut head_checked = None;
    let (behind, ahead) = if has_upstream {
        let counts = match git(
            root,
            &["rev-list", "--left-right", "--count", "@{u}...HEAD"],
        ) {
            Ok(counts) => {
                head_checked = Some(true);
                counts
            }
            Err(_) => String::new(),
        };
        let mut counts = counts.split_whitespace().map(|n| n.parse().unwrap_or(0));
        (counts.next().unwrap_or(0), counts.next().unwrap_or(0))
    } else if *head_checked.get_or_insert_with(|| has_head(root)) {
        (0, rev_count(root, &["HEAD", "--not", "--remotes"]))
    } else {
        (0, 0)
    };
    let on_default = default_branch.as_deref() == Some(branch.as_str());
    let merged = !on_default
        && *head_checked.get_or_insert_with(|| has_head(root))
        && default_base_ref
            .as_deref()
            .is_some_and(|base| landed(root, base, "HEAD"));
    let pull_request = match (query_pr, upstream_oid.as_deref()) {
        (true, Some(oid)) if !on_default && !merged => {
            open_pull_request_cached(root, &branch, oid, force_pr)
        }
        _ => None,
    };
    GitSyncState {
        merged,
        has_remote: remote.is_some(),
        has_upstream,
        ahead,
        behind,
        pull_request,
        default_branch,
        branch: Some(branch),
        operation,
        remotes,
        prepared_message: read_prepared_message(&prepared_paths),
    }
}

/// Runs `gh <args>` in `root`, without prompts. A missing `gh` is said plainly, and one still
/// waiting on the network after git's limit for the network is stopped.
///
/// # Errors
///
/// Returns an error when `gh` is not installed, times out, or exits with a non-zero status.
pub fn gh(root: &str, args: &[&str]) -> Result<String, Error> {
    let mut cmd = crate::platform::host_command("gh");
    cmd.args(args)
        .current_dir(root)
        .env("GH_PROMPT_DISABLED", "1");
    let what = format!(
        "gh {}",
        args.iter().take(2).copied().collect::<Vec<_>>().join(" ")
    );
    let out = match crate::platform::ssh::output(&cmd, None, NETWORK_LIMIT) {
        Some(out) => out,
        None => output_within(crate::platform::ssh::prepare(cmd)?, NETWORK_LIMIT, &what),
    }
    .map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Error::Message(
            "Pull requests need the GitHub CLI: install gh and run gh auth login".into(),
        ),
        _ => Error::Message(format!("Failed to run gh: {e}")),
    })?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(Error::Message(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ))
    }
}

/// Where one of a pull request's checks stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Failed,
    Pending,
    Passed,
}

/// Reads one entry of `gh pr view`'s `statusCheckRollup`: a GitHub Actions run, or a status
/// another service set. Skipped and neutral runs count as passed.
#[must_use]
pub fn check_state(check: &serde_json::Value) -> CheckState {
    let failed = |s: &str| {
        matches!(
            s,
            "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE"
        )
    };
    if let Some(state) = check["state"].as_str() {
        return match state {
            "PENDING" | "EXPECTED" => CheckState::Pending,
            s if failed(s) => CheckState::Failed,
            _ => CheckState::Passed,
        };
    }
    if check["status"].as_str() != Some("COMPLETED") {
        CheckState::Pending
    } else if check["conclusion"].as_str().is_some_and(failed) {
        CheckState::Failed
    } else {
        CheckState::Passed
    }
}

/// The branch's open pull request as `gh pr view` gives it: its number, URL, checks, comments
/// and reviews.
///
/// # Errors
///
/// Returns an error when `gh` fails or the branch has no open pull request.
pub fn pull_request_view(root: &str) -> Result<serde_json::Value, Error> {
    let fields = "number,url,state,statusCheckRollup,comments,reviews";
    let out = gh(root, &["pr", "view", "--json", fields])?;
    let value: serde_json::Value = serde_json::from_str(&out).map_err(|e| e.to_string())?;
    if value["state"] != "OPEN" {
        return Err("The branch has no open pull request".into());
    }
    Ok(value)
}

/// The checks of a pull request read by [`pull_request_view`].
pub fn pull_request_checks(pr: &serde_json::Value) -> impl Iterator<Item = &serde_json::Value> {
    pr["statusCheckRollup"].as_array().into_iter().flatten()
}

/// Cached [`open_pull_request`] for `(root, branch, upstream_oid)` within [`PR_CACHE_TTL`].
fn open_pull_request_cached(
    root: &str,
    branch: &str,
    upstream_oid: &str,
    force_refresh: bool,
) -> Option<PullRequest> {
    let now = Instant::now();
    if !force_refresh {
        let cache = OPEN_PRS.locked();
        if let Some(entry) = cache
            .iter()
            .find(|e| e.root == root && e.branch == branch && e.upstream_oid == upstream_oid)
            && now.saturating_duration_since(entry.at) < PR_CACHE_TTL
        {
            return entry.pr.clone();
        }
    }
    let pr = open_pull_request(root);
    let mut cache = OPEN_PRS.locked();
    cache.retain(|e| !(e.root == root && e.branch == branch));
    if cache.len() >= PR_CACHE_MAX {
        cache.remove(0);
    }
    cache.push(OpenPrCacheEntry {
        root: root.to_owned(),
        branch: branch.to_owned(),
        upstream_oid: upstream_oid.to_owned(),
        at: Instant::now(),
        pr: pr.clone(),
    });
    pr
}

/// The branch's open pull request, if `gh` can tell, with where its checks stand and how many
/// comments and reviews it has.
fn open_pull_request(root: &str) -> Option<PullRequest> {
    let value = pull_request_view(root).ok()?;
    let states: Vec<CheckState> = pull_request_checks(&value).map(check_state).collect();
    let count = |state| states.iter().filter(|s| **s == state).count() as u32;
    let len = |key: &str| value[key].as_array().map_or(0, Vec::len) as u32;
    Some(PullRequest {
        number: value["number"].as_u64()? as u32,
        url: value["url"].as_str()?.to_string(),
        failed: count(CheckState::Failed),
        pending: count(CheckState::Pending),
        passed: count(CheckState::Passed),
        comments: len("comments") + len("reviews"),
    })
}

/// What pull request text is written from: the branches, the commits since the default branch,
/// and their diff, cut to fit one command line on every system. Also returns the base.
///
/// # Errors
///
/// Returns an error when the default branch cannot be determined, when on the default branch, or
/// when git fails.
pub fn branch_summary(root: &str) -> Result<(String, String), Error> {
    let branch = git_branch(root).unwrap_or_default();
    let remote = push_remote(root);
    let (base, has_remote_ref) =
        probe_default_branch(root, remote.as_deref()).ok_or_else(|| {
            Error::Message("Can't tell which branch the pull request goes into".into())
        })?;
    if base == branch {
        return Err(Error::Message(format!(
            "{branch} is the default branch: open a pull request from another branch"
        )));
    }
    let base_ref = format_base_ref(remote.as_deref(), base.clone(), has_remote_ref);
    let range = format!("{base_ref}...HEAD");
    let commits = git(
        root,
        &[
            "log",
            "--oneline",
            "--no-decorate",
            &format!("{base_ref}..HEAD"),
        ],
    )?;
    let stat = git(root, &["diff", "--stat", &range])?;
    let patch = git(
        root,
        &["diff", "--no-color", "--no-ext-diff", "--minimal", &range],
    )?;
    let summary = format!(
        "Base branch: {base}\nHead branch: {branch}\n\nCommits:\n{}\n\nDiff stat:\n{}\n\nDiff patch:\n{}",
        truncated(&commits, 4_000),
        truncated(&stat, 4_000),
        truncated(&patch, 12_000)
    );
    Ok((base, summary))
}

/// Opens a pull request for the pushed branch into `base` with `gh`, and returns it. Without a
/// `title`, gh fills the title and body in from the commits. An open one is returned as it is.
///
/// # Errors
///
/// Returns an error when `gh` fails or returns unexpected output.
pub fn create_pull_request(
    root: &str,
    base: &str,
    text: Option<(&str, &str)>,
) -> Result<PullRequest, Error> {
    // Never serve a cached lookup here so closing a PR and opening a new one works immediately.
    invalidate_open_pr_cache(root);
    if let Some(existing) = open_pull_request(root) {
        return Ok(existing);
    }
    let mut args = vec!["pr", "create", "--base", base];
    match text {
        Some((title, body)) => args.extend(["--title", title, "--body", body]),
        None => args.push("--fill"),
    }
    let out = gh(root, &args)?;
    let url = out
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with("http"))
        .ok_or_else(|| Error::Message(format!("gh opened no pull request: {}", out.trim())))?;
    invalidate_open_pr_cache(root);
    Ok(PullRequest {
        number: url
            .rsplit('/')
            .next()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0),
        url: url.to_string(),
        // Nothing has run or been said on a pull request just opened.
        failed: 0,
        pending: 0,
        passed: 0,
        comments: 0,
    })
}
