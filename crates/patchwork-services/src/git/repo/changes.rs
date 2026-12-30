//! The working tree: its files, what changed in them, and keeping or reverting a change.

use crate::platform::Locked;
use crate::platform::Error;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

use crate::git::model::{DiffSide, FileChange};

use super::run::{git, git_failed, git_output, git_raw, git_succeeds, has_head, is_untracked};

/// Parses `git diff --numstat -z` into (path, additions, deletions). Renames
/// carry an extra NUL-separated origin path before the new path.
fn parse_numstat(out: &str) -> Vec<(String, u32, u32)> {
    let mut entries = Vec::new();
    let mut tokens = out.split('\0');
    while let Some(token) = tokens.next() {
        let mut parts = token.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = if path.is_empty() {
            tokens.next(); // origin path of a rename
            match tokens.next() {
                Some(new) => new.to_string(),
                None => break,
            }
        } else {
            path.to_string()
        };
        // Binary files report "-" for both counts.
        entries.push((
            path,
            added.parse().unwrap_or(0),
            deleted.parse().unwrap_or(0),
        ));
    }
    entries
}

/// A file's size and modified time, and the lines it had then.
type Counted = (u64, SystemTime, u32);

/// Line counts of untracked files, by path.
static LINE_COUNTS: LazyLock<Mutex<HashMap<PathBuf, Counted>>> = LazyLock::new(Default::default);

/// Number of lines in an untracked file, as [`crate::platform::files::paths::count_lines`] counts them. A
/// file is read again only once its size or modified time changes.
fn line_count(path: &Path) -> u32 {
    let stamp = std::fs::symlink_metadata(path).and_then(|m| Ok((m.len(), m.modified()?)));
    let Ok((len, modified)) = stamp else { return 0 };
    let mut cache = LINE_COUNTS.locked();
    if let Some(&(l, m, count)) = cache.get(path)
        && (l, m) == (len, modified)
    {
        return count;
    }
    let count = crate::platform::files::paths::count_lines(path);
    cache.insert(path.to_path_buf(), (len, modified, count));
    count
}

/// Forgets the counts of files under `root` that are not in `untracked`, its untracked files now,
/// so files committed or deleted since are not kept.
fn forget_counts(root: &Path, untracked: &HashSet<PathBuf>) {
    LINE_COUNTS
        .locked()
        .retain(|path, _| !path.starts_with(root) || untracked.contains(path));
}

/// Most files a mention menu offers; a large repo is cut off here.
const MAX_LISTED_FILES: usize = 5000;

/// Files git knows about: tracked files and untracked ones that are not ignored. A folder
/// that is not a git repository has none.
///
/// # Errors
///
/// Returns an error when `git ls-files` fails.
pub fn list_files(root: &str) -> Result<Vec<String>, Error> {
    if !git_succeeds(root, &["rev-parse", "--is-inside-work-tree"]) {
        return Ok(vec![]);
    }
    let out = git(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    Ok(out
        .split('\0')
        .filter(|path| !path.is_empty())
        .take(MAX_LISTED_FILES)
        .map(String::from)
        .collect())
}

/// Returns the repository-relative prefix for `root` (empty when `root` is the repository root).
///
/// For local paths without `GIT_DIR` or `GIT_WORK_TREE` overrides whose `.git` entry sits directly
/// inside `root` (either a worktree `.git` file or a `.git/HEAD` file), `root` is already the
/// repository root, so `git rev-parse --show-prefix` can be skipped without spawning a subprocess.
fn repo_prefix(root: &str) -> Result<String, Error> {
    if !crate::platform::ssh::is_remote(root)
        && std::env::var_os("GIT_DIR").is_none()
        && std::env::var_os("GIT_WORK_TREE").is_none()
    {
        let dot_git = Path::new(root).join(".git");
        if dot_git.is_file() || dot_git.join("HEAD").is_file() {
            return Ok(String::new());
        }
    }
    let out = git(root, &["rev-parse", "--show-prefix"])?;
    Ok(out.trim_end_matches(['\r', '\n']).to_string())
}

/// Normalizes a porcelain v2 status byte (`.` for unmodified) to the porcelain v1 convention (` `).
fn v2_code(byte: u8) -> char {
    match byte as char {
        '.' => ' ',
        other => other,
    }
}

/// One parsed status entry: `(index_code, worktree_code, path, optional_origin_path)`.
type StatusEntry = (char, char, String, Option<String>);

/// Branch and commit-head summary parsed from `git status --porcelain=v2 --branch -z`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitBranchStatus {
    /// Checked-out branch name, or `"HEAD"` when detached; `None` outside a git repository.
    pub branch: Option<String>,
    /// Current `HEAD` commit OID (`# branch.oid`), or `"(initial)"` on an unborn branch.
    pub head_oid: Option<String>,
    /// Upstream ahead/behind counts (`# branch.ab`, e.g. `"+1 -0"`), when an upstream is configured.
    pub branch_ab: Option<String>,
}

/// Parses `git status --porcelain=v2 --branch -z` output into branch/head metadata and raw
/// `(x, y, path, origin)` tuples still carrying any repo prefix.
fn parse_porcelain_v2(status: &str) -> (GitBranchStatus, Vec<StatusEntry>) {
    let mut info = GitBranchStatus::default();
    let mut raw = Vec::new();
    let mut entries = status.split('\0');
    while let Some(entry) = entries.next() {
        if entry.is_empty() {
            continue;
        }
        if let Some(head) = entry.strip_prefix("# branch.head ") {
            if head == "(detached)" {
                info.branch = Some("HEAD".to_string());
            } else if !head.is_empty() {
                info.branch = Some(head.to_string());
            }
            continue;
        }
        if let Some(oid) = entry.strip_prefix("# branch.oid ") {
            if !oid.is_empty() {
                info.head_oid = Some(oid.to_string());
            }
            continue;
        }
        if let Some(ab) = entry.strip_prefix("# branch.ab ") {
            if !ab.is_empty() {
                info.branch_ab = Some(ab.to_string());
            }
            continue;
        }
        if entry.starts_with('#') {
            continue;
        }
        if let Some(path) = entry.strip_prefix("? ") {
            raw.push(('?', '?', path.to_string(), None));
            continue;
        }
        if let Some(rest) = entry.strip_prefix("1 ") {
            let mut parts = rest.splitn(8, ' ');
            let Some(xy) = parts.next() else { continue };
            let Some(path) = parts.nth(6) else { continue };
            let bytes = xy.as_bytes();
            if bytes.len() < 2 {
                continue;
            }
            raw.push((v2_code(bytes[0]), v2_code(bytes[1]), path.to_string(), None));
            continue;
        }
        if let Some(rest) = entry.strip_prefix("2 ") {
            let mut parts = rest.splitn(9, ' ');
            let Some(xy) = parts.next() else { continue };
            let Some(path) = parts.nth(7) else { continue };
            let bytes = xy.as_bytes();
            if bytes.len() < 2 {
                continue;
            }
            let origin = entries.next().map(str::to_string);
            raw.push((
                v2_code(bytes[0]),
                v2_code(bytes[1]),
                path.to_string(),
                origin,
            ));
            continue;
        }
        if let Some(rest) = entry.strip_prefix("u ") {
            let mut parts = rest.splitn(10, ' ');
            let Some(xy) = parts.next() else { continue };
            let Some(path) = parts.nth(8) else { continue };
            let bytes = xy.as_bytes();
            if bytes.len() < 2 {
                continue;
            }
            raw.push((v2_code(bytes[0]), v2_code(bytes[1]), path.to_string(), None));
        }
    }
    (info, raw)
}

/// The project's uncommitted changes with their line counts: `git status`, plus one
/// `git diff HEAD` for the counts when a tracked file changed.
///
/// # Errors
///
/// Returns an error when `git` cannot be run for a reason other than being absent, or when `git
/// status` or `git diff` fails in a repository.
pub fn git_changes(root: &str) -> Result<Vec<FileChange>, Error> {
    let out = match git_output(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--",
            ".",
        ],
    ) {
        Ok(out) => out,
        // Without git installed, a folder has no changes, as one that is not a repository.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(git_failed(e)),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // A folder that is not a git repository has no changes.
        if err.contains("not a git repository") {
            return Ok(vec![]);
        }
        return Err(Error::Git(format!("git status: {}", err.trim())));
    }
    let status = String::from_utf8_lossy(&out.stdout).into_owned();
    // Git names each file from the repository's top, which the project may sit below; the rest of
    // Patchwork names it from the project.
    let prefix = if status.is_empty() {
        String::new()
    } else {
        repo_prefix(root)?
    };

    let mut parsed = Vec::new();
    let mut entries = status.split('\0');
    while let Some(entry) = entries.next() {
        // Each entry is "XY <path>"; rename/copy entries are followed by the origin path.
        if entry.len() < 4 {
            continue;
        }
        let (x, y) = (entry.as_bytes()[0] as char, entry.as_bytes()[1] as char);
        let path = &entry[3..];
        let path = path
            .strip_prefix(prefix.as_str())
            .unwrap_or(path)
            .to_string();
        let origin = (matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C'))
            .then(|| entries.next())
            .flatten()
            .map(|from| {
                from.strip_prefix(prefix.as_str())
                    .unwrap_or(from)
                    .to_string()
            });
        // A folder with a repository of its own inside is one entry ending in `/`: not a file to
        // stage, diff or delete.
        if path.ends_with('/') {
            continue;
        }
        parsed.push((x, y, path, origin));
    }
    finish_git_changes(root, parsed)
}

/// Like [`git_changes`], reading branch, `HEAD` OID, and upstream ahead/behind counts from the
/// same `git status --porcelain=v2 --branch -z` invocation instead of spawning separate probes.
///
/// The branch metadata is returned alongside the changes result so a later diff or line-count
/// error preserves the header already reported by `git status`.
pub fn git_changes_with_status(root: &str) -> (GitBranchStatus, Result<Vec<FileChange>, Error>) {
    let out = match git_output(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
            "--",
            ".",
        ],
    ) {
        Ok(out) => out,
        // Without git installed, a folder has no changes, as one that is not a repository.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (GitBranchStatus::default(), Ok(vec![]));
        }
        Err(e) => return (GitBranchStatus::default(), Err(git_failed(e))),
    };
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // A folder that is not a git repository has no changes.
        if err.contains("not a git repository") {
            return (GitBranchStatus::default(), Ok(vec![]));
        }
        return (
            GitBranchStatus::default(),
            Err(Error::Git(format!("git status: {}", err.trim()))),
        );
    }
    let status = String::from_utf8_lossy(&out.stdout);
    let (info, raw) = parse_porcelain_v2(&status);
    let prefix = if raw.is_empty() {
        String::new()
    } else {
        match repo_prefix(root) {
            Ok(prefix) => prefix,
            Err(e) => return (info, Err(e)),
        }
    };
    let mut parsed = Vec::with_capacity(raw.len());
    for (x, y, path, origin) in raw {
        let path = path
            .strip_prefix(prefix.as_str())
            .unwrap_or(&path)
            .to_string();
        let origin = origin.map(|from| {
            from.strip_prefix(prefix.as_str())
                .unwrap_or(&from)
                .to_string()
        });
        // A folder with a repository of its own inside is one entry ending in `/`: not a file to
        // stage, diff or delete.
        if path.ends_with('/') {
            continue;
        }
        parsed.push((x, y, path, origin));
    }
    (info, finish_git_changes(root, parsed))
}

/// Like [`git_changes`], reading the checked-out branch name from the same `git status`
/// invocation (`--porcelain=v2 --branch -z`) instead of spawning a separate branch probe.
///
/// The branch name is returned alongside the changes result so a later diff or line-count error
/// preserves the branch already reported by `git status`.
pub fn git_changes_with_branch(root: &str) -> (Option<String>, Result<Vec<FileChange>, Error>) {
    let (info, changes) = git_changes_with_status(root);
    (info.branch, changes)
}

fn finish_git_changes(root: &str, parsed: Vec<StatusEntry>) -> Result<Vec<FileChange>, Error> {
    let mut counts: HashMap<String, (u32, u32)> = HashMap::new();
    let tracked_changed = parsed.iter().any(|(x, y, _, _)| !(*x == '?' && *y == '?'));
    if tracked_changed {
        // Staged and unstaged changes in one diff against the last commit, as the diff view shows
        // them: a renamed file by what changed in it. A repository with no commits yet has no
        // HEAD, so its two parts are added up.
        let numstats = match numstat(root, &["HEAD"]) {
            Ok(out) => vec![out],
            Err(_) => vec![numstat(root, &[])?, numstat(root, &["--cached"])?],
        };
        for (path, added, deleted) in numstats.iter().flat_map(|out| parse_numstat(out)) {
            let entry = counts.entry(path).or_default();
            entry.0 += added;
            entry.1 += deleted;
        }
    }
    // A file staged and changed again since is shown twice, each part with its own lines.
    let both_parts = parsed.iter().any(|&(x, y, _, _)| {
        let unmerged = x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D');
        !unmerged && !matches!(x, ' ' | '?') && y != ' '
    });
    let part = |args: &[&str]| -> Result<HashMap<String, (u32, u32)>, Error> {
        if !both_parts {
            return Ok(HashMap::new());
        }
        Ok(parse_numstat(&numstat(root, args)?)
            .into_iter()
            .map(|(path, added, deleted)| (path, (added, deleted)))
            .collect())
    };
    let (staged_part, unstaged_part) = (part(&["--cached"])?, part(&[])?);

    // On an SSH host the untracked files are counted in one command rather than read here.
    let remote_counts = match crate::platform::ssh::split(root) {
        Some(at) => {
            let untracked: Vec<String> = parsed
                .iter()
                .filter(|(x, y, _, _)| *x == '?' && *y == '?')
                .map(|(_, _, path, _)| path.clone())
                .collect();
            Some(crate::platform::ssh::fs::line_counts(
                at.host, at.path, &untracked,
            )?)
        }
        None => None,
    };
    let name = |code: char| match code {
        '?' => "untracked",
        'A' => "added",
        'D' => "deleted",
        'R' => "renamed",
        _ => "modified",
    };
    let mut changes = Vec::new();
    let mut untracked = HashSet::new();
    for (x, y, path, origin) in parsed {
        // Both sides changed it in a merge, rebase, or cherry-pick, and git left it to resolve.
        let unmerged = x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D');
        let staged = !unmerged && x != ' ' && x != '?';
        let status = if unmerged {
            "conflicted"
        } else {
            name(if x == ' ' { y } else { x })
        };
        let (additions, deletions) = if x == '?' {
            if let Some(counts) = &remote_counts {
                (counts.get(&path).copied().unwrap_or(0), 0)
            } else {
                let file = Path::new(root).join(&path);
                let count = line_count(&file);
                untracked.insert(file);
                (count, 0)
            }
        } else {
            counts.get(&path).copied().unwrap_or((0, 0))
        };
        let worktree = (staged && y != ' ').then(|| name(y).to_string());
        let parts = worktree.as_ref().map(|_| {
            let lines = |part: &HashMap<String, (u32, u32)>| part.get(&path).copied();
            (
                lines(&staged_part).unwrap_or_default(),
                lines(&unstaged_part).unwrap_or_default(),
            )
        });
        changes.push(FileChange {
            renamed_from: origin.filter(|_| matches!(x, 'R') || matches!(y, 'R')),
            conflict: unmerged.then(|| conflict_kind(x, y).to_string()),
            parts,
            path,
            status: status.into(),
            additions,
            deletions,
            staged,
            worktree,
        });
    }
    if remote_counts.is_none() {
        forget_counts(Path::new(root), &untracked);
    }
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(changes)
}

/// Untracked files under `root`, named from it, with their line counts.
///
/// # Errors
///
/// Returns an error when `git ls-files` or remote line counting fails.
pub(super) fn untracked_changes(root: &str) -> Result<Vec<FileChange>, Error> {
    let out = git(
        root,
        &[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            ".",
        ],
    )?;
    let mut paths: Vec<&str> = out
        .split('\0')
        .filter(|path| !path.is_empty() && !path.ends_with('/'))
        .collect();
    if paths.is_empty() {
        if crate::platform::ssh::split(root).is_none() {
            forget_counts(Path::new(root), &HashSet::new());
        }
        return Ok(Vec::new());
    }
    paths.sort_unstable();
    let remote_counts = match crate::platform::ssh::split(root) {
        Some(at) => {
            let owned: Vec<String> = paths.iter().map(|&p| p.to_string()).collect();
            Some(crate::platform::ssh::fs::line_counts(
                at.host, at.path, &owned,
            )?)
        }
        None => None,
    };
    let mut changes = Vec::with_capacity(paths.len());
    let mut untracked = HashSet::new();
    for path in paths {
        let additions = if let Some(counts) = &remote_counts {
            counts.get(path).copied().unwrap_or(0)
        } else {
            let file = Path::new(root).join(path);
            let count = line_count(&file);
            untracked.insert(file);
            count
        };
        changes.push(FileChange {
            path: path.to_string(),
            status: "untracked".into(),
            additions,
            ..FileChange::default()
        });
    }
    if remote_counts.is_none() {
        forget_counts(Path::new(root), &untracked);
    }
    Ok(changes)
}

/// Runs `git diff --numstat` with `args`, renamed files counted by what changed in them.
fn numstat(root: &str, args: &[&str]) -> Result<String, Error> {
    let mut all = vec!["diff", "--numstat", "-z", "--relative", "-M"];
    all.extend_from_slice(args);
    git(root, &all)
}

/// How a file is in conflict, from the two letters `git status` gives it.
fn conflict_kind(x: char, y: char) -> &'static str {
    match (x, y) {
        ('D', 'D') => "both deleted",
        ('A', 'A') => "both added",
        ('A', 'U') => "added by us",
        ('U', 'A') => "added by them",
        ('D', 'U') => "deleted by us",
        ('U', 'D') => "deleted by them",
        _ => "both modified",
    }
}

/// The porcelain v1 status codes for a single path, when it has changes.
#[derive(Clone, Copy)]
struct SingleFileStatus {
    x: char,
    y: char,
}

impl SingleFileStatus {
    fn is_untracked(self) -> bool {
        self.x == '?' && self.y == '?'
    }

    /// Under a single-path status, a staged rename shows up as added (`A`) because git cannot pair
    /// it with the deleted origin path without scanning the rest of the index.
    fn maybe_staged_rename(self) -> bool {
        matches!(self.x, 'A' | 'R' | 'C')
    }
}

/// Runs `git status --porcelain=v1 -z` for `rel` alone and parses its `(x, y)` codes.
fn single_file_status(root: &str, rel: &str) -> Result<Option<SingleFileStatus>, Error> {
    let out = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--",
            rel,
        ],
    )?;
    let entry = out.split('\0').next().unwrap_or_default();
    let bytes = entry.as_bytes();
    if bytes.len() < 4 {
        return Ok(None);
    }
    Ok(Some(SingleFileStatus {
        x: bytes[0] as char,
        y: bytes[1] as char,
    }))
}

/// The diff of `rel` against the last commit, or all of it when untracked.
///
/// `side` narrows it to the staged part, or to the part not staged. A renamed file is compared with
/// the file it was; callers that already hold `FileChange::renamed_from` can pass it in
/// `known_origin` to avoid a full-index rename scan.
///
/// # Errors
///
/// Returns an error when `git` fails to run or to diff the file.
pub fn git_file_diff(
    root: &str,
    rel: &str,
    side: DiffSide,
    known_origin: Option<&str>,
) -> Result<String, Error> {
    let status = single_file_status(root, rel)?;
    if status.is_some_and(SingleFileStatus::is_untracked) {
        let out = git_raw(root, &["diff", "--no-index", "--", "/dev/null", rel])?;
        // `diff --no-index` exits 1 whenever the files differ, which is the normal case here.
        if !matches!(out.status.code(), Some(0 | 1)) {
            return Err(Error::Git(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let mut head: Option<bool> = None;
    let mut repo_has_head = || *head.get_or_insert_with(|| has_head(root));
    let origin = if side == DiffSide::Unstaged
        || !status.is_some_and(SingleFileStatus::maybe_staged_rename)
    {
        None
    } else if let Some(from) = known_origin {
        Some(from.to_string())
    } else if repo_has_head() {
        renamed_from_in_head(root, rel)?
    } else {
        None
    };
    let diff = |how: &[&str]| {
        let mut args = vec!["diff", "--no-color", "--no-ext-diff", "-M"];
        args.extend_from_slice(how);
        args.push("--");
        args.extend(origin.as_deref());
        args.push(rel);
        git(root, &args)
    };
    match side {
        DiffSide::Staged => diff(&["--cached"]),
        DiffSide::Unstaged => diff(&[]),
        DiffSide::All if repo_has_head() => diff(&["HEAD"]),
        // No commits yet, so there is no HEAD to diff against: show staged and unstaged parts.
        DiffSide::All => Ok(diff(&["--cached"])? + &diff(&[])?),
    }
}

/// Takes `rel` back out of the index, leaving the file as it is. A file staged as renamed has
/// its old name's deletion unstaged with it.
///
/// # Errors
///
/// Returns an error when `git` cannot unstage the path.
pub fn unstage_file(root: &str, rel: &str) -> Result<(), Error> {
    if !has_head(root) {
        return git(root, &["rm", "--cached", "-q", "--", rel]).map(|_| ());
    }
    let origin = renamed_from_in_head(root, rel)?;
    restore(root, &["--staged"], rel)?;
    match origin {
        Some(origin) => restore(root, &["--staged"], &origin),
        None => Ok(()),
    }
}

/// Takes everything under `root` back out of the index, leaving the files as they are.
///
/// # Errors
///
/// Returns an error when `git` cannot unstage the folder.
pub fn unstage_all(root: &str) -> Result<(), Error> {
    if has_head(root) {
        restore(root, &["--staged"], ".")
    } else {
        git(root, &["rm", "--cached", "-r", "-q", "--", "."]).map(|_| ())
    }
}

/// Whether the file `rel` still has the markers git writes around a conflict. A file that can't
/// be read, such as a deleted or binary one, has none.
#[must_use]
pub fn has_conflict_markers(root: &str, rel: &str) -> bool {
    if crate::platform::ssh::split(root).is_some() {
        // `--check` exits non-zero when it finds any, and names them on its output.
        return git_raw(root, &["diff", "--check", "--", rel]).is_ok_and(|out| {
            String::from_utf8_lossy(&out.stdout).contains("leftover conflict marker")
        });
    }
    std::fs::read_to_string(Path::new(root).join(rel)).is_ok_and(|text| {
        let starts = |mark: &str| text.lines().any(|line| line.starts_with(mark));
        starts("<<<<<<< ") && starts(">>>>>>> ")
    })
}

/// Adds `rel` to the `.gitignore` at `root`. A file git already tracks stays tracked.
///
/// # Errors
///
/// Returns an error when the file cannot be read or written.
pub fn ignore(root: &str, rel: &str) -> Result<(), Error> {
    if crate::platform::ssh::split(root).is_some() {
        return Err("Edit .gitignore on the host to ignore a file there".into());
    }
    let list = Path::new(root).join(".gitignore");
    let mut text = match std::fs::read_to_string(&list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    let line = format!("/{}", rel.trim_start_matches('/'));
    if text.lines().any(|l| l.trim() == line) {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&line);
    text.push('\n');
    std::fs::write(&list, text).map_err(Error::from)
}

/// Stages the changes to `rel`.
///
/// # Errors
///
/// Returns an error when `git add` fails for the path.
pub fn accept_file(root: &str, rel: &str) -> Result<(), Error> {
    git(root, &["add", "--", rel]).map(|_| ())
}

/// Throws away the changes to `rel`, staged and not, deleting it when git does not track it. A
/// file staged as renamed gets its old name back.
///
/// # Errors
///
/// Returns an error when the path is outside the project, `git` cannot restore or remove it, or the
/// file cannot be deleted.
pub fn revert_file(root: &str, rel: &str) -> Result<(), Error> {
    if is_untracked(root, rel)? {
        return remove(root, rel);
    }
    if git_succeeds(root, &["cat-file", "-e", &format!("HEAD:./{rel}")]) {
        return restore(root, &["--source=HEAD", "--staged", "--worktree"], rel);
    }
    // Newly added file: drop it from the index and delete it from disk.
    let origin = renamed_from(root, rel)?;
    git(root, &["rm", "--cached", "-f", "-q", "--", rel])?;
    remove(root, rel)?;
    match origin {
        Some(origin) => restore(root, &["--source=HEAD", "--staged", "--worktree"], &origin),
        None => Ok(()),
    }
}

/// Throws away the changes to `rel` that are not staged, keeping what is, and deletes it when git
/// does not track it.
///
/// # Errors
///
/// Returns an error when the path is outside the project, or `git` cannot restore or remove it.
pub fn discard_unstaged(root: &str, rel: &str) -> Result<(), Error> {
    if is_untracked(root, rel)? {
        return remove(root, rel);
    }
    restore(root, &["--worktree"], rel)
}

/// Runs `git restore <how> -- rel`.
fn restore(root: &str, how: &[&str], rel: &str) -> Result<(), Error> {
    let mut args = vec!["restore"];
    args.extend_from_slice(how);
    args.extend_from_slice(&["--", rel]);
    git(root, &args).map(|_| ())
}

/// The path, from `root`, that the staged file `rel` was renamed from, if it was.
fn renamed_from(root: &str, rel: &str) -> Result<Option<String>, Error> {
    if !has_head(root) {
        return Ok(None);
    }
    renamed_from_in_head(root, rel)
}

/// Like [`renamed_from`], when the caller has already verified that `HEAD` exists.
fn renamed_from_in_head(root: &str, rel: &str) -> Result<Option<String>, Error> {
    let out = git(
        root,
        &[
            "diff",
            "--cached",
            "--name-status",
            "-z",
            "-M",
            "--relative",
            "HEAD",
        ],
    )?;
    let mut fields = out.split('\0');
    while let Some(status) = fields.next() {
        if status.starts_with(['R', 'C']) {
            let (Some(from), Some(to)) = (fields.next(), fields.next()) else {
                break;
            };
            if to == rel && status.starts_with('R') {
                return Ok(Some(from.to_string()));
            }
        } else {
            fields.next();
        }
    }
    Ok(None)
}

/// Removes the project file `rel`, refused outside the project. A link is removed itself, never
/// what it leads to, and a file already gone counts as removed.
///
/// On this computer the file goes to the Trash, where it can be got back, since git never had
/// it; when there is no Trash to move it to, such as on some network or external drives, it stays
/// and the error says so. On an SSH host it is deleted, as its prompt says.
fn remove(root: &str, rel: &str) -> Result<(), Error> {
    if let Some(at) = crate::platform::ssh::split(root) {
        return crate::platform::ssh::fs::remove_inside(at.host, at.path, rel);
    }
    let path = crate::platform::files::paths::entry_inside(Path::new(root), rel)?;
    if path.symlink_metadata().is_err() {
        return Ok(());
    }
    crate::platform::files::paths::move_to_trash(&path).map_err(|e| {
        log::warn!(path:% = path.display(), error:% = e; "could not move {{path}} to the Trash: {{error}}");
        format!("Couldn't move {rel} to the Trash, so it was kept: {e}").into()
    })
}
