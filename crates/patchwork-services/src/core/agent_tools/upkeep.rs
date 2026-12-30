//! Keeping the chat's work in order: bringing its branch up to date with the base branch, and
//! seeing how much disk Patchwork's data takes.

// Rust guideline compliant 2026-10-09

use std::path::Path;

use patchwork_domain::chats::{CardAction, CardKind, CardRow, ToolCard};
use serde_json::{Value, json};

use super::delivery::size_text;
use super::{Cx, count, row, spec, text};
use crate::core::Error;

pub(super) const SYNC: &str = "sync_with_base_branch";
pub(super) const STORAGE: &str = "get_storage_usage";

/// The most commits a sync card lists.
const COMMITS_SHOWN: usize = 10;

pub(super) fn tools() -> Vec<Value> {
    vec![
        spec(
            SYNC,
            "Bring the chat's branch up to date with its base branch: fetch it and merge it in, or rebase onto it. Stops and undoes it on a conflict, naming the files. Needs no uncommitted changes. Patchwork asks the person first.",
            json!({
                "base": {"type": "string", "description": "The branch to sync with, such as origin/main; the remote's default branch by default"},
                "strategy": {"type": "string", "enum": ["merge", "rebase"], "description": "merge (the default) or rebase"},
            }),
            &[],
        ),
        spec(
            STORAGE,
            "Show how much disk Patchwork's data takes: this chat's folder, every chat's, the task worktrees and the rest.",
            json!({}),
            &[],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        SYNC => sync(cx, args),
        STORAGE => Ok(storage(cx)),
        _ => return None,
    })
}

/// Runs git in `dir`; its output, or an error with what it printed.
fn git(dir: &Path, args: &[&str]) -> Result<String, Error> {
    let out = crate::git::git_command(&dir.to_string_lossy())
        .args(args)
        .env("GIT_EDITOR", "true")
        .output()
        .map_err(|e| format!("Could not run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.trim();
        Err(if said.is_empty() {
            format!("git {} failed", args.join(" "))
        } else {
            said.to_string()
        }
        .into())
    }
}

/// Validates a git ref or remote name so it cannot be parsed as a CLI flag.
fn validate_git_ref(value: &str, label: &str) -> Result<(), Error> {
    if value.is_empty()
        || value.starts_with('-')
        || value.contains("..")
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("Invalid git {label}: {value}").into());
    }
    Ok(())
}

/// The branch to sync with: the one asked for, or the remote's default branch.
fn base_branch(dir: &Path, asked: &str) -> Result<String, Error> {
    if !asked.is_empty() {
        validate_git_ref(asked, "branch")?;
        return Ok(asked.to_string());
    }
    if let Ok(head) = git(
        dir,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    ) {
        return Ok(head);
    }
    ["origin/main", "origin/master"]
        .into_iter()
        .find(|b| git(dir, &["rev-parse", "--verify", "--quiet", b]).is_ok())
        .map(str::to_string)
        .ok_or_else(|| "The repository has no origin/main or origin/master; give base".into())
}

/// The files git left in conflict.
fn conflicts(dir: &Path) -> Vec<String> {
    git(dir, &["diff", "--name-only", "--diff-filter=U"])
        .map(|out| out.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

fn sync(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let dir = cx.workdir();
    git(&dir, &["rev-parse", "--is-inside-work-tree"])
        .map_err(|e| format!("The chat does not work in a git repository: {e}"))?;
    let rebase = match text(args, "strategy") {
        "" | "merge" => false,
        "rebase" => true,
        other => return Err(format!("strategy is merge or rebase, not {other}").into()),
    };
    let changed = git(&dir, &["status", "--porcelain"])?;
    if !changed.is_empty() {
        return Err(format!(
            "Commit or put away the changes first: {} changed",
            count(changed.lines().count(), "file", "files")
        )
        .into());
    }
    let branch = git(&dir, &["branch", "--show-current"])?;
    if branch.is_empty() {
        return Err("The chat's checkout is not on a branch".into());
    }
    let base = base_branch(&dir, text(args, "base"))?;
    let verb = if rebase { "Rebase" } else { "Merge" };
    cx.confirm(
        &format!("Sync {branch} with {base}"),
        &format!(
            "The agent wants to fetch and {} {base} {} {branch}.",
            verb.to_lowercase(),
            if rebase { "under" } else { "into" }
        ),
    )?;
    if let Some((remote, name)) = base.split_once('/')
        && validate_git_ref(remote, "remote").is_ok()
        && validate_git_ref(name, "branch").is_ok()
        && git(&dir, &["remote", "get-url", "--", remote]).is_ok()
    {
        git(&dir, &["fetch", "--", remote, name])?;
    }
    let range = format!("HEAD..{base}");
    let log = git(&dir, &["log", "--format=%h%x09%s", &range])?;
    let commits: Vec<&str> = log.lines().filter(|l| !l.is_empty()).collect();
    if commits.is_empty() {
        return Ok(ToolCard::new(
            CardKind::List,
            format!("{branch} is up to date with {base}"),
        )
        .data(json!({"branch": branch, "base": base, "commits": 0}))
        .to_json());
    }
    let ran = if rebase {
        git(&dir, &["rebase", &base])
    } else {
        git(&dir, &["merge", "--no-edit", &base])
    };
    if let Err(e) = ran {
        let files = conflicts(&dir);
        let _ = git(&dir, &[if rebase { "rebase" } else { "merge" }, "--abort"]);
        if files.is_empty() {
            return Err(e);
        }
        let mut card = ToolCard::new(
            CardKind::Findings,
            format!(
                "{} conflict with {base}",
                count(files.len(), "file", "files")
            ),
        )
        .body(format!(
            "{verb} stopped and was undone; {branch} is as it was."
        ));
        for file in &files {
            card = card.row(CardRow {
                label: file.clone(),
                path: Some(dir.join(file).to_string_lossy().into_owned()),
                ..CardRow::default()
            });
        }
        return Ok(card
            .data(json!({"branch": branch, "base": base, "conflicts": files}))
            .to_json());
    }
    let done = if rebase { "Rebased" } else { "Merged" };
    let mut card = ToolCard::new(
        CardKind::List,
        format!(
            "{done} {} from {base}",
            count(commits.len(), "commit", "commits")
        ),
    );
    for line in commits.iter().take(COMMITS_SHOWN) {
        let (hash, subject) = line.split_once('\t').unwrap_or((line, ""));
        card = card.row(row(subject.to_string(), hash.to_string()));
    }
    if commits.len() > COMMITS_SHOWN {
        card = card.body(format!("The newest {COMMITS_SHOWN} are listed."));
    }
    Ok(card
        .data(json!({"branch": branch, "base": base, "commits": commits.len(), "strategy": if rebase { "rebase" } else { "merge" }}))
        .to_json())
}

/// The bytes the files under `path` take, links not followed.
pub(super) fn disk_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| disk_size(&entry.path()))
        .sum()
}

fn storage(cx: &Cx<'_>) -> String {
    let core = cx.core;
    let data = core
        .chats_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let folder = disk_size(&data);
    // The database with its journal, which may be kept apart from the data folder.
    let database = core.store.database_path();
    let database_size: u64 = ["", "-wal", "-shm"]
        .iter()
        .map(|end| {
            let mut name = database.as_os_str().to_owned();
            name.push(end);
            disk_size(Path::new(&name))
        })
        .sum();
    let inside = database.starts_with(&data);
    let total = folder + if inside { 0 } else { database_size };
    let this_chat = disk_size(&core.chat_dir(&cx.chat.id));
    let parts = [
        ("Chats", disk_size(&core.chats_dir)),
        ("Task worktrees", disk_size(&core.worktrees_dir)),
        ("Pasted pictures", disk_size(&core.pasted_dir)),
        ("Backgrounds", disk_size(&core.backgrounds_dir)),
        ("Database", database_size),
    ];
    let rest = total.saturating_sub(parts.iter().map(|(_, n)| n).sum());
    let mut card = ToolCard::new(
        CardKind::List,
        format!("Patchwork's data takes {}", size_text(total)),
    )
    .row(row("This chat", size_text(this_chat)));
    for (label, size) in parts {
        card = card.row(row(label, size_text(size)));
    }
    card = card.row(row("Everything else", size_text(rest)));
    let mut worktrees: Vec<(String, u64)> = std::fs::read_dir(&core.worktrees_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                disk_size(&e.path()),
            )
        })
        .collect();
    worktrees.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
    worktrees.truncate(3);
    card.action(CardAction::Reveal {
        label: "Show in files".into(),
        path: data.to_string_lossy().into_owned(),
    })
    .data(json!({
        "total": total,
        "folder": data,
        "database": database,
        "this_chat": this_chat,
        "parts": parts.iter().map(|(l, n)| json!({"name": l, "bytes": n})).collect::<Vec<_>>(),
        "largest_worktrees": worktrees.iter().map(|(n, s)| json!({"name": n, "bytes": s})).collect::<Vec<_>>(),
    }))
    .to_json()
}
