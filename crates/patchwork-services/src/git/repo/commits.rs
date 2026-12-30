//! Commits: staging and writing one, and reading the log.

use crate::platform::Error;
use std::collections::HashSet;

use crate::git::model::{CommitDetail, CommitOptions, GitCommit, GitRef};

use super::branches::created_from_in_reflog;
use super::compare::parse_raw_numstat;
use super::run::{explained, git, git_branch, git_raw, git_succeeds, has_head};
use super::sync::remote_summary;

/// Stages every change under `root`, untracked files included, for a commit of everything there.
/// The rest of the repository stays as it is when `root` is one of its folders. Refused while a
/// file is still in conflict, since staging it would commit its conflict markers.
pub(crate) fn stage_all(root: &str) -> Result<(), Error> {
    if !git(root, &["diff", "--name-only", "--diff-filter=U"])?
        .trim()
        .is_empty()
    {
        return Err(Error::Message(
            "Resolve the merge conflicts before committing".into(),
        ));
    }
    git(root, &["add", "-A", "--", "."]).map(|_| ())
}

/// Readies the index for a commit of `root`: what is staged there is committed as it is, and
/// everything is staged only when nothing is, or when `all` asks for it.
///
/// # Errors
///
/// Returns an error when a file is still in conflict, when `git` fails, or when `root` is a
/// folder of a larger repository that has files staged outside it, which the commit would take.
pub fn stage_for_commit(root: &str, all: bool) -> Result<(), Error> {
    if all || git_succeeds(root, &["diff", "--cached", "--quiet", "--", "."]) {
        stage_all(root)?;
    }
    if git(root, &["rev-parse", "--show-prefix"])?
        .trim()
        .is_empty()
    {
        return Ok(());
    }
    let staged = |within: &[&str]| -> Result<usize, Error> {
        let mut args = vec!["diff", "--cached", "--name-only", "-z"];
        args.extend_from_slice(within);
        Ok(git(root, &args)?
            .split('\0')
            .filter(|p| !p.is_empty())
            .count())
    };
    let outside = staged(&[])?.saturating_sub(staged(&["--", "."])?);
    if outside > 0 {
        return Err(Error::Message(format!(
            "{outside} staged {} outside this project's folder would go into the commit. Unstage \
             {} first.",
            if outside == 1 { "file" } else { "files" },
            if outside == 1 { "it" } else { "them" },
        )));
    }
    Ok(())
}

/// The first `max` characters of `text`, marked when cut.
#[must_use]
pub fn truncated(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}\n[truncated]", &text[..end]),
        None => text.to_string(),
    }
}

/// What a commit message is written from: the branch, the staged files and their patch, cut to
/// fit one command line on every system.
///
/// # Errors
///
/// Returns an error when nothing is staged or git diff fails.
pub fn staged_summary(root: &str) -> Result<String, Error> {
    let files = git(root, &["diff", "--cached", "--name-status"])?;
    if files.trim().is_empty() {
        return Err(Error::Message("Nothing to commit".into()));
    }
    let patch = git(
        root,
        &[
            "diff",
            "--cached",
            "--no-color",
            "--no-ext-diff",
            "--minimal",
        ],
    )?;
    let branch = git_branch(root).unwrap_or_else(|| "(detached)".into());
    Ok(format!(
        "Branch: {branch}\n\nStaged files:\n{}\n\nStaged patch:\n{}",
        truncated(&files, 4_000),
        truncated(&patch, 16_000)
    ))
}

/// Commits what is staged with `message`, and returns the new commit's hash.
///
/// The repository's hooks run unless `options` skips them, and a hook that refuses the commit is
/// quoted, from both of its outputs. Amending with a blank `message` keeps the last commit's.
///
/// # Errors
///
/// Returns an error when nothing is staged, `git` cannot run, or `git commit` fails, for example
/// when a hook refuses the commit or git has no name and email to sign it with.
pub fn commit(root: &str, message: &str, options: CommitOptions) -> Result<String, Error> {
    // A merge whose result is the branch as it was still has a merge commit to write.
    if !options.amend
        && !options.allow_empty
        && git_succeeds(root, &["diff", "--cached", "--quiet"])
        && !git_succeeds(root, &["rev-parse", "-q", "--verify", "MERGE_HEAD"])
    {
        return Err(Error::Message("Nothing to commit".into()));
    }
    let mut args = vec!["commit"];
    for (on, flag) in [
        (options.amend, "--amend"),
        (options.signoff, "--signoff"),
        (options.no_verify, "--no-verify"),
        (options.allow_empty, "--allow-empty"),
    ] {
        if on {
            args.push(flag);
        }
    }
    if options.amend && message.trim().is_empty() {
        args.push("--no-edit");
    } else {
        args.extend(["-m", message]);
    }
    let out = git_raw(root, &args)?;
    if !out.status.success() {
        let said = [&out.stderr, &out.stdout]
            .map(|o| String::from_utf8_lossy(o).trim().to_string())
            .into_iter()
            .filter(|o| !o.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        return Err(explained(Error::Git(format!("git commit: {said}"))));
    }
    Ok(git(root, &["rev-parse", "HEAD"])?.trim().to_string())
}

/// A commit's message body, its author's email, and the files it changed against its first
/// parent.
///
/// # Errors
///
/// Returns an error when `git show` fails, as for a hash the repository lacks.
pub fn commit_detail(root: &str, hash: &str) -> Result<CommitDetail, Error> {
    let out = git(
        root,
        &[
            "show",
            "--no-show-signature",
            "--format=%aE%x1f%b",
            "-z",
            "-M",
            "--diff-merges=first-parent",
            "--raw",
            "--numstat",
            hash,
            "--",
        ],
    )?;
    let (header, diff) = out.split_once('\0').unwrap_or((&out, ""));
    let (email, body) = header.split_once('\x1f').unwrap_or_default();
    let diff = diff
        .strip_prefix("\r\n")
        .or_else(|| diff.strip_prefix('\n'))
        .unwrap_or(diff);
    let files = parse_raw_numstat(diff);
    Ok(CommitDetail {
        body: body.trim().to_string(),
        email: email.to_string(),
        files,
    })
}

/// Reads `%D` with full ref names, such as `HEAD -> refs/heads/main, tag: refs/tags/v1`.
fn parse_refs(decoration: &str) -> Vec<GitRef> {
    decoration
        .split(", ")
        .filter_map(|part| {
            let (head, name) = match part.strip_prefix("HEAD -> ") {
                Some(name) => (true, name),
                None => (false, part.strip_prefix("tag: ").unwrap_or(part)),
            };
            let (kind, short) = if let Some(n) = name.strip_prefix("refs/heads/") {
                (if head { "head" } else { "branch" }, n)
            } else if let Some(n) = name.strip_prefix("refs/remotes/") {
                ("remote", n)
            } else {
                ("tag", name.strip_prefix("refs/tags/")?)
            };
            // `origin/HEAD` only repeats the remote's default branch.
            (!short.ends_with("/HEAD")).then(|| GitRef {
                name: short.to_string(),
                kind: kind.to_string(),
            })
        })
        .collect()
}

struct LogRefs {
    has_upstream: bool,
    base: Option<String>,
    has_any_remote: bool,
}

/// Resolves `HEAD` liveness, `@{u}`, the branch base ref, and remote presence in at most 4
/// targeted git calls (`rev-parse`, optional `reflog`, `remote -v`, `for-each-ref`).
fn resolve_log_refs(root: &str) -> Option<LogRefs> {
    // Fails on unborn HEAD or outside a repository; succeeds with `<sha>\n<full-ref-or-HEAD>`.
    let head = git(root, &["rev-parse", "HEAD", "--symbolic-full-name", "HEAD"]).ok()?;
    let own_ref = head
        .lines()
        .nth(1)
        .map(str::trim)
        .filter(|line| line.starts_with("refs/heads/"))
        .map(ToOwned::to_owned);

    let created_from = own_ref
        .as_deref()
        .and_then(|own| created_from_in_reflog(root, own));
    let (has_any_remote, push_remote) = remote_summary(root);

    let from_remote = created_from.as_deref().map(|f| format!("refs/remotes/{f}"));
    let from_local = created_from
        .as_deref()
        .map(|f| format!("refs/heads/{f}"))
        .filter(|local| own_ref.as_deref() != Some(local.as_str()));
    let remote_head = push_remote
        .as_deref()
        .map(|r| format!("refs/remotes/{r}/HEAD"));
    let remote_main = push_remote
        .as_deref()
        .map(|r| format!("refs/remotes/{r}/main"));
    let remote_master = push_remote
        .as_deref()
        .map(|r| format!("refs/remotes/{r}/master"));

    let mut candidates = Vec::with_capacity(6);
    for candidate in [
        own_ref.as_deref(),
        from_remote.as_deref(),
        from_local.as_deref(),
        remote_head.as_deref(),
        remote_main.as_deref(),
        remote_master.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    }

    let mut has_upstream = false;
    let mut has_from_remote = false;
    let mut from_local_exists = false;
    let mut from_local_upstream: Option<String> = None;
    let mut remote_head_target: Option<String> = None;
    let mut has_remote_main = false;
    let mut has_remote_master = false;

    if !candidates.is_empty() {
        let mut args = vec![
            "for-each-ref",
            "--format=%(refname)%09%(symref)%09%(upstream)%09%(upstream:trackshort)",
        ];
        args.extend_from_slice(&candidates);
        if let Ok(out) = git(root, &args) {
            for line in out.lines() {
                let mut fields = line.split('\t');
                let Some(name) = fields.next() else {
                    continue;
                };
                let symref = fields.next().unwrap_or_default();
                let upstream = fields.next().unwrap_or_default();
                // `%(upstream:trackshort)` is non-empty (`=`, `>`, `<`, `<>`) iff the upstream ref
                // currently resolves to an object, avoiding locale-dependent `[gone]` matching.
                let live_upstream = (!upstream.is_empty()
                    && !fields.next().unwrap_or_default().is_empty())
                .then(|| upstream.to_string());

                if own_ref.as_deref() == Some(name) {
                    has_upstream = live_upstream.is_some();
                }
                if from_remote.as_deref() == Some(name) {
                    has_from_remote = true;
                }
                if from_local.as_deref() == Some(name) {
                    from_local_exists = true;
                    from_local_upstream = live_upstream;
                }
                if remote_head.as_deref() == Some(name)
                    && let Some(r) = push_remote.as_deref()
                    && symref.starts_with(&format!("refs/remotes/{r}/"))
                {
                    remote_head_target = Some(symref.to_string());
                }
                if remote_main.as_deref() == Some(name) {
                    has_remote_main = true;
                }
                if remote_master.as_deref() == Some(name) {
                    has_remote_master = true;
                }
            }
        }
    }

    let base = if has_from_remote {
        from_remote
    } else if from_local_exists {
        from_local_upstream.or(from_local)
    } else if remote_head_target.is_some() {
        remote_head_target
    } else if has_remote_main {
        remote_main
    } else if has_remote_master {
        remote_master
    } else {
        None
    };

    Some(LogRefs {
        has_upstream,
        base,
        has_any_remote,
    })
}

/// Up to `limit` commits after the first `skip`, newest first in graph order.
///
/// They are those of the checked-out branch, its upstream, and the branch it was made from, else
/// the remote's default one. A folder without commits has none.
///
/// # Errors
///
/// Returns an error when `git log` or `git rev-list` fails.
pub fn search_log(
    root: &str,
    skip: usize,
    limit: usize,
    query: &str,
) -> Result<Vec<GitCommit>, Error> {
    let Some(refs) = resolve_log_refs(root) else {
        return Ok(vec![]);
    };
    let skip = format!("--skip={skip}");
    let limit = format!("--max-count={limit}");
    let filter = if let Some(author) = query.strip_prefix("author:") {
        format!("--author={}", author.trim())
    } else {
        format!("--grep={query}")
    };
    let mut args = vec![
        "-c",
        "i18n.logOutputEncoding=UTF-8",
        "log",
        "--no-show-signature",
        "--topo-order",
        "--decorate=full",
        "--format=%H%x1f%P%x1f%aN%x1f%at%x1f%D%x1f%s%x1e",
        &skip,
        &limit,
    ];
    if !query.is_empty() {
        args.extend(["--fixed-strings", "--regexp-ignore-case", &filter]);
    }
    args.push("HEAD");
    if refs.has_upstream {
        args.push("@{u}");
    }
    // The branch this one goes back into, so what it has that the branch lacks shows too.
    if let Some(base) = &refs.base {
        args.push(base);
    }
    args.push("--");
    let out = git(root, &args)?;
    if out.trim().is_empty() {
        return Ok(vec![]);
    }
    // Commits no remote branch has are not pushed yet; with no remote there is nowhere to push.
    let unpushed: HashSet<String> = if refs.has_any_remote {
        git(root, &["rev-list", "HEAD", "--not", "--remotes"])?
            .lines()
            .map(String::from)
            .collect()
    } else {
        HashSet::new()
    };
    Ok(out
        .split('\x1e')
        .filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').split('\x1f');
            let hash = fields.next().filter(|h| !h.is_empty())?.to_string();
            Some(GitCommit {
                pushed: !unpushed.contains(&hash),
                hash,
                parents: fields
                    .next()?
                    .split_whitespace()
                    .map(String::from)
                    .collect(),
                author: fields.next()?.to_string(),
                time: fields.next()?.parse().unwrap_or(0),
                refs: parse_refs(fields.next()?),
                subject: fields.next()?.to_string(),
                chat_id: None,
                replies: Vec::new(),
            })
        })
        .collect())
}

/// The files under `root` changed by commits since `since` (seconds since the epoch).
///
/// A file an agent changed and committed in one turn is in neither `git status` before nor after
/// it; this finds it by committer date.
#[must_use]
pub fn committed_since(root: &str, since: u64) -> Vec<String> {
    committed_since_inner(root, since, false)
}

/// Like [`committed_since`], when the caller already verified from `git status` that `HEAD`
/// resolves to a real commit, avoiding a redundant `git rev-parse --verify HEAD` subprocess.
#[must_use]
pub fn committed_since_known_head(root: &str, since: u64) -> Vec<String> {
    committed_since_inner(root, since, true)
}

fn committed_since_inner(root: &str, since: u64, head_verified: bool) -> Vec<String> {
    let since = format!("--since=@{since}");
    let args = [
        "log",
        &since,
        "--no-merges",
        "--format=",
        "--name-only",
        "-z",
        "--relative",
        "--",
        ".",
    ];
    // A folder with no commits yet, or no repository, has none.
    if !head_verified && !has_head(root) {
        return Vec::new();
    }
    match git(root, &args) {
        Ok(out) => {
            let mut seen = HashSet::new();
            out.split('\0')
                .filter(|p| !p.is_empty() && seen.insert(*p))
                .map(String::from)
                .collect()
        }
        Err(e) => {
            log::warn!(error:% = e; "could not list the files a turn's commits changed: {{error}}");
            Vec::new()
        }
    }
}
