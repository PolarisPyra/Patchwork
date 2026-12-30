//! A branch against the commit it left another branch at: every file it changed since, committed
//! or not, and one file's diff over that span.

use crate::platform::Error;
use std::collections::HashMap;

use crate::git::model::{DiffSide, FileChange};

use super::changes::{git_file_diff, untracked_changes};
use super::run::{git, is_untracked};

/// The files under `root`, named from it, that differ from commit `base`: what commits made since
/// and what is changed and not committed yet, untracked files included.
///
/// # Errors
///
/// Returns an error when `git diff` or `git ls-files` fails, as for a commit the repository lacks.
pub fn changes_since(root: &str, base: &str) -> Result<Vec<FileChange>, Error> {
    let out = git(
        root,
        &[
            "diff",
            "-z",
            "-M",
            "--relative",
            "--raw",
            "--numstat",
            base,
            "--",
            ".",
        ],
    )?;
    let mut files = parse_raw_numstat(&out);
    files.extend(untracked_changes(root)?);
    Ok(files)
}

/// The diff of `rel` from commit `base` to the file as it is now. An untracked file shows all of
/// it.
///
/// # Errors
///
/// Returns an error when `git` fails to run or to diff the file.
pub fn diff_since(root: &str, rel: &str, base: &str) -> Result<String, Error> {
    if is_untracked(root, rel)? {
        return git_file_diff(root, rel, DiffSide::All, None);
    }
    git(root, &["diff", "-M", base, "--", rel])
}

/// Reads combined `git diff -z --raw --numstat` output into changes with line counts in one pass.
pub(super) fn parse_raw_numstat(out: &str) -> Vec<FileChange> {
    let mut files = Vec::new();
    let mut counts: HashMap<&str, (u32, u32)> = HashMap::new();
    let mut fields = out.split('\0');
    let mut in_raw = true;
    while let Some(token) = fields.next() {
        if token.is_empty() {
            continue;
        }
        if in_raw {
            if token.starts_with(':') {
                let code = token.rsplit_once(' ').map_or("", |(_, c)| c);
                let renamed = code.starts_with(['R', 'C']);
                let from = renamed.then(|| fields.next()).flatten();
                let Some(path) = fields.next() else { break };
                files.push(FileChange {
                    path: path.to_string(),
                    status: match code.chars().next() {
                        Some('A' | 'C') => "added",
                        Some('D') => "deleted",
                        Some('R') => "renamed",
                        _ => "modified",
                    }
                    .into(),
                    renamed_from: from.filter(|_| code.starts_with('R')).map(String::from),
                    ..FileChange::default()
                });
                continue;
            }
            in_raw = false;
        }
        let mut parts = token.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = if path.is_empty() {
            fields.next(); // origin path of a rename
            match fields.next() {
                Some(new) => new,
                None => break,
            }
        } else {
            path
        };
        // Binary files report "-" for both counts.
        counts.insert(
            path,
            (added.parse().unwrap_or(0), deleted.parse().unwrap_or(0)),
        );
    }
    for file in &mut files {
        if let Some(&(additions, deletions)) = counts.get(file.path.as_str()) {
            file.additions = additions;
            file.deletions = deletions;
        }
    }
    files
}
