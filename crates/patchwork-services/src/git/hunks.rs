//! One change of a file's diff at a time: staging it, taking it back out of the index, or
//! discarding it from the file, and which of a file's changes are staged.

use std::io::Write;
use std::process::Stdio;

use crate::platform::Error;

use crate::git::repo::{
    LOCAL_LIMIT, accept_file, git, git_command, has_head, is_untracked, revert_file,
};
use crate::git::model::HunkAction;

/// A file's part of a diff: its header lines, and each change from its `@@` line on.
#[derive(Default)]
struct Section {
    header: String,
    hunks: Vec<String>,
}

fn sections(diff: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for line in diff.split_inclusive('\n') {
        if line.starts_with("diff --git ") || out.is_empty() {
            out.push(Section::default());
        }
        let Some(section) = out.last_mut() else {
            continue;
        };
        if line.starts_with("@@") {
            section.hunks.push(line.to_string());
        } else if let Some(hunk) = section.hunks.last_mut() {
            hunk.push_str(line);
        } else {
            section.header.push_str(line);
        }
    }
    out
}

/// Each change of `diff` as a patch of its own, with its file's header.
fn patches(diff: &str) -> Vec<(String, String)> {
    sections(diff)
        .into_iter()
        .flat_map(|section| {
            let header = section.header;
            section.hunks.into_iter().map(move |hunk| {
                let mut patch = format!("{header}{hunk}");
                if !patch.ends_with('\n') {
                    patch.push('\n');
                }
                (hunk, patch)
            })
        })
        .collect()
}

/// The file's diff as the diff view shows it, the reply's when `turn` `(before, after)` is given
/// and else against HEAD, but with paths from the repository's top, where a patch of it applies.
fn file_diff(root: &str, rel: &str, turn: Option<(&str, &str)>) -> Result<String, Error> {
    let diff = |args: &[&str]| {
        let mut all = vec!["diff", "--no-color", "--no-ext-diff"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--", rel]);
        git(root, &all)
    };
    match turn {
        Some((before, after)) => diff(&[before, after]),
        None if has_head(root) => diff(&["HEAD"]),
        // No commits yet: the staged part, then the rest, as the diff view gets it.
        None => Ok(diff(&["--cached"])? + &diff(&[])?),
    }
}

/// Runs `git apply <args>` on `patch` in `top`, the repository's top folder.
fn apply(top: &str, args: &[&str], patch: &str) -> Result<(), Error> {
    let mut logged_args = vec!["apply"];
    logged_args.extend_from_slice(args);
    let trace = crate::git::CommandLog::start(top, &logged_args, 1);
    trace.context_with(|| format!("stdin_bytes={}", patch.len()));
    let result: Result<_, Error> = (|| {
        let mut cmd = git_command(top);
        cmd.arg("apply").args(args);
        if let Some(out) = crate::platform::ssh::output(&cmd, Some(patch.as_bytes()), LOCAL_LIMIT) {
            return out.map_err(Error::from);
        }
        let mut child = crate::platform::ssh::prepare(cmd)?
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Git(format!("Failed to run git: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(patch.as_bytes())?;
        }
        child.wait_with_output().map_err(Error::from)
    })();
    trace.finish(&result);
    let out = result?;
    if out.status.success() {
        Ok(())
    } else {
        Err(Error::Git(
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ))
    }
}

/// A change without its `@@` line, whose line numbers differ between the diff against the last
/// commit and the one against the index.
fn body(hunk: &str) -> &str {
    hunk.split_once('\n')
        .map_or("", |(_, body)| body)
        .trim_end_matches('\n')
}

/// The patch of the change `hunk` in the file's diff with `args`: the one with its text, else
/// the first with its lines.
fn patch_in(root: &str, rel: &str, args: &[&str], hunk: &str) -> Result<Option<String>, Error> {
    let mut all = vec!["diff", "--no-color", "--no-ext-diff"];
    all.extend_from_slice(args);
    all.extend_from_slice(&["--", rel]);
    let found = patches(&git(root, &all)?);
    let wanted = hunk.trim_end_matches('\n');
    let exact = found
        .iter()
        .position(|(own, _)| own.trim_end_matches('\n') == wanted);
    let at = exact.or_else(|| found.iter().position(|(own, _)| body(own) == body(wanted)));
    Ok(at
        .and_then(|at| found.into_iter().nth(at))
        .map(|(_, patch)| patch))
}

fn toplevel(root: &str) -> Result<String, Error> {
    let top = git(root, &["rev-parse", "--show-toplevel"])?;
    Ok(crate::platform::ssh::same_host(root, top.trim()))
}

/// Stages, unstages, or discards the change of the file's diff whose text is `hunk`.
///
/// `hunk` runs from the change's `@@` line on. In a file staged in part, the change is found by
/// its lines, whose numbers the index counts differently. Refused when the file changed so that
/// the change is no longer in its diff.
///
/// # Errors
///
/// Returns an error when the file's diff cannot be read, the change is no longer in it, the change
/// is not staged and cannot be unstaged, or `git apply` refuses it.
pub fn apply_hunk(
    root: &str,
    rel: &str,
    turn: Option<(&str, &str)>,
    hunk: &str,
    action: HunkAction,
) -> Result<(), Error> {
    // A new file's diff is one change, and git has no index entry to apply it against.
    if turn.is_none() && is_untracked(root, rel)? {
        return match action {
            HunkAction::Stage => accept_file(root, rel),
            HunkAction::Discard => revert_file(root, rel),
            HunkAction::Unstage => Err(Error::Message("This change isn't staged".into())),
        };
    }
    let top = toplevel(root)?;
    let refused = |what: &'static str| move |_| Error::Message(what.to_string());
    // A file staged in part: the change is looked for where the action works, since against the
    // last commit it may be joined with a staged neighbor, or sit at other line numbers than the
    // index has.
    if turn.is_none() && has_head(root) {
        let (side, apply_args): (&[&str], &[&str]) = match action {
            HunkAction::Stage => (&[], &["--cached"]),
            HunkAction::Unstage => (&["--cached"], &["--cached", "--reverse"]),
            HunkAction::Discard => (&[], &["--reverse"]),
        };
        if let Some(patch) = patch_in(root, rel, side, hunk)? {
            return apply(&top, apply_args, &patch)
                .map_err(refused("The file changed since. Look at its diff again."));
        }
    }
    let wanted = hunk.trim_end_matches('\n');
    let patch = patches(&file_diff(root, rel, turn)?)
        .into_iter()
        .find(|(hunk, _)| hunk.trim_end_matches('\n') == wanted)
        .map(|(_, patch)| patch)
        .ok_or_else(|| Error::Message("The file changed since. Look at its diff again.".into()))?;
    match action {
        HunkAction::Stage => apply(&top, &["--cached"], &patch).map_err(refused(
            "The staged copy of the file no longer fits this change",
        )),
        HunkAction::Unstage => apply(&top, &["--cached", "--reverse"], &patch)
            .map_err(refused("This change isn't staged")),
        HunkAction::Discard => {
            apply(&top, &["--reverse"], &patch).map_err(refused(
                "The file was edited around this change since, so it can't be taken out cleanly",
            ))?;
            // A staged copy goes too, so the change is gone rather than hidden behind the index.
            // A reply's change is left there, since the index may hold it as committed.
            if turn.is_none() {
                let _ = apply(&top, &["--cached", "--reverse"], &patch);
            }
            Ok(())
        }
    }
}

/// Which changes in an already-computed `diff` are staged, in its order. `diff` must use
/// repository-root-relative paths (such as `git diff --no-color --no-ext-diff HEAD -- <rel>`).
///
/// # Errors
///
/// Returns an error when the repository's top-level folder cannot be found or git cannot check
/// the file's status.
pub fn staged_hunks_in_diff(root: &str, rel: &str, diff: &str) -> Result<Vec<bool>, Error> {
    if is_untracked(root, rel)? || git(root, &["diff", "--cached", "--quiet", "--", rel]).is_ok() {
        return Ok(Vec::new());
    }
    let top = toplevel(root)?;
    Ok(patches(diff)
        .iter()
        .map(|(_, patch)| apply(&top, &["--cached", "--reverse", "--check"], patch).is_ok())
        .collect())
}

/// Which changes of the file's diff are staged, in its order. Empty when the file has nothing
/// staged, which also leaves out a reply's changes that were committed since.
///
/// # Errors
///
/// Returns an error when the repository's top-level folder cannot be found or the file's diff
/// cannot be read.
pub fn staged_hunks(root: &str, rel: &str, turn: Option<(&str, &str)>) -> Result<Vec<bool>, Error> {
    if is_untracked(root, rel)? || git(root, &["diff", "--cached", "--quiet", "--", rel]).is_ok() {
        return Ok(Vec::new());
    }
    let top = toplevel(root)?;
    Ok(patches(&file_diff(root, rel, turn)?)
        .iter()
        .map(|(_, patch)| apply(&top, &["--cached", "--reverse", "--check"], patch).is_ok())
        .collect())
}
