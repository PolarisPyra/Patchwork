//! The files a turn changed, and each one's diff, read from the trees kept at its start and end.

use crate::core::Error;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use serde::Serialize;
use super::checkpoint::{files_on_disk, git, run};
use crate::core::chats::TurnTrees;

/// Where a file a turn changed stands now.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnFileState {
    /// Still differs from the last commit.
    Uncommitted,
    /// Matches the last commit.
    Committed,
    /// Back to how it was before the turn.
    Reverted,
    /// Deleted by the turn, or since.
    Deleted,
    /// The turn left it as it was.
    Unchanged,
}

/// A file a turn changed: lines added and removed by the turn, and where it stands now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnFile {
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
    pub state: TurnFileState,
}

/// What a turn did to one file: the lines it added and removed, and the file's blob before it.
#[derive(Debug, Clone)]
struct Change {
    additions: u32,
    deletions: u32,
    deleted: bool,
    before: String,
}

/// What one turn did to its files, by project-relative path.
type Changes = Arc<HashMap<String, Change>>;

/// A turn in one project, and the paths it was compared over.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct TurnKey {
    root: String,
    before: String,
    after: String,
    paths: Vec<String>,
}

/// What each turn read so far did. Its trees never change, so neither does the answer.
static COMPARED: LazyLock<Mutex<HashMap<TurnKey, Changes>>> = LazyLock::new(Mutex::default);
/// Most turns kept in [`COMPARED`]; past it, it starts over.
const MOST_COMPARED: usize = 4096;
/// Most bytes of paths one git command is given, well under what a command line may hold.
const MOST_PATH_BYTES: usize = 32 * 1024;

/// Whether `path` is inside the project. Git refuses a whole comparison over one path outside it.
fn is_inside(path: &str) -> bool {
    let path = std::path::Path::new(path);
    path.is_relative()
        && !path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// The output of `git diff-tree --stdin -z --raw --numstat`, by the pair of trees compared.
///
/// Each pair is a `before after\n` line, then `:mode mode blob blob letter\0path\0` for each file,
/// then `added\tdeleted\tpath\0` for each (`-` for binary files).
fn read_changes(out: &str) -> HashMap<(&str, &str), HashMap<&str, Change>> {
    let mut turns: HashMap<(&str, &str), HashMap<&str, Change>> = HashMap::new();
    let mut at = ("", "");
    let mut fields = out.split('\0');
    while let Some(mut field) = fields.next() {
        // A turn that changed none of the paths is its line alone, with no `\0` after it.
        while !field.starts_with(':') {
            let Some((trees, rest)) = field.split_once('\n') else {
                break;
            };
            let Some(pair) = trees.split_once(' ') else {
                break;
            };
            at = pair;
            turns.entry(at).or_default();
            field = rest;
        }
        if let Some(raw) = field.strip_prefix(':') {
            let Some(path) = fields.next() else { break };
            let mut raw = raw.split(' ').skip(2);
            let before = raw.next().unwrap_or_default().to_string();
            let change = Change {
                additions: 0,
                deletions: 0,
                deleted: raw.nth(1) == Some("D"),
                before,
            };
            turns.entry(at).or_default().insert(path, change);
            continue;
        }
        let mut counts = field.splitn(3, '\t');
        if let (Some(added), Some(deleted), Some(path)) =
            (counts.next(), counts.next(), counts.next())
            && let Some(change) = turns.get_mut(&at).and_then(|turn| turn.get_mut(path))
        {
            change.additions = added.parse().unwrap_or(0);
            change.deletions = deleted.parse().unwrap_or(0);
        }
    }
    turns
}

/// Compares the turns in `keys` with one git command, and keeps what each did.
fn compare(
    root: &str,
    keys: Vec<TurnKey>,
    found: &mut HashMap<TurnKey, Changes>,
) -> Result<(), Error> {
    let mut args = vec![
        "diff-tree",
        "--stdin",
        "-r",
        "-z",
        "--relative",
        "--no-renames",
        "--raw",
        "--no-abbrev",
        "--numstat",
        "--",
    ];
    let paths: BTreeSet<&str> = keys
        .iter()
        .flat_map(|key| key.paths.iter().map(String::as_str))
        .collect();
    args.extend(paths);
    let mut pairs = String::new();
    for key in &keys {
        pairs.extend([&key.before, " ", &key.after, "\n"]);
    }
    let out = run(root, None, &args, Some(pairs.as_bytes()))?;
    let out = String::from_utf8_lossy(&out.stdout);
    let turns = read_changes(&out);
    let mut kept = COMPARED.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() + keys.len() > MOST_COMPARED {
        kept.clear();
    }
    for key in keys {
        // Git skips a turn whose trees it no longer has.
        let Some(turn) = turns.get(&(key.before.as_str(), key.after.as_str())) else {
            continue;
        };
        let changes: Changes = Arc::new(
            key.paths
                .iter()
                .filter_map(|path| Some((path.clone(), turn.get(path.as_str())?.clone())))
                .collect(),
        );
        found.insert(key.clone(), Arc::clone(&changes));
        kept.insert(key, changes);
    }
    Ok(())
}

/// The blob each of `paths` is on disk now, or none for one git cannot read, such as a file
/// deleted a moment ago.
fn blobs_now(root: &str, paths: &[&str]) -> Vec<Option<String>> {
    if paths.is_empty() {
        return Vec::new();
    }
    // Relative to the project, where git runs, so the same names work on an SSH host.
    let names = paths.join("\n") + "\n";
    let args = ["hash-object", "--stdin-paths"];
    match run(root, None, &args, Some(names.as_bytes())) {
        Ok(out) => {
            let out = String::from_utf8_lossy(&out.stdout);
            let mut blobs = out.lines().map(String::from);
            paths.iter().map(|_| blobs.next()).collect()
        }
        // One unreadable file fails the whole command, so it is looked for by halves.
        Err(_) if paths.len() > 1 => {
            let (first, rest) = paths.split_at(paths.len() / 2);
            let mut blobs = blobs_now(root, first);
            blobs.extend(blobs_now(root, rest));
            blobs
        }
        Err(_) => vec![None],
    }
}

/// What each turn did to its paths (project-relative), and where each file stands now, or none
/// for a turn whose snapshots are gone.
///
/// The turns are read together, so a chat costs a few `git` commands however many replies it has:
/// one comparison for the turns not compared before, and two reads of the files as they are now.
///
/// A path outside the project, such as a file the agent wrote in its own settings, has no entry:
/// the turn's snapshots hold only the project.
///
/// # Errors
///
/// Returns an error when a `git` command that compares the turns' snapshots fails.
pub fn turns_files(
    root: &str,
    turns: &[(TurnTrees, Vec<String>)],
) -> Result<Vec<Option<Vec<TurnFile>>>, Error> {
    turns_files_with_sizes(root, turns, None)
}

/// Like [`turns_files`], reusing a pre-fetched remote `sizes` result when provided so callers
/// avoid repeating `Request::Sizes` over SSH.
///
/// # Errors
///
/// Returns an error when a `git` command that compares the turns' snapshots fails.
pub fn turns_files_with_sizes(
    root: &str,
    turns: &[(TurnTrees, Vec<String>)],
    known_sizes: Option<&Result<HashMap<String, Option<u64>>, Error>>,
) -> Result<Vec<Option<Vec<TurnFile>>>, Error> {
    let keys: Vec<TurnKey> = turns
        .iter()
        .map(|(turn, paths)| TurnKey {
            root: root.to_string(),
            before: turn.before.clone(),
            after: turn.after.clone(),
            paths: paths.iter().filter(|p| is_inside(p)).cloned().collect(),
        })
        .collect();
    let mut changes: HashMap<TurnKey, Changes> = HashMap::new();
    let mut unread: Vec<TurnKey> = Vec::new();
    {
        let kept = COMPARED.lock().unwrap_or_else(PoisonError::into_inner);
        for key in &keys {
            // With no paths, git would compare the whole project.
            if key.paths.is_empty() {
                continue;
            }
            match kept.get(key) {
                Some(known) => {
                    changes.insert(key.clone(), Arc::clone(known));
                }
                None => unread.push(key.clone()),
            }
        }
    }
    let mut group: Vec<TurnKey> = Vec::new();
    let mut bytes = 0;
    for key in unread {
        let size: usize = key.paths.iter().map(|p| p.len() + 1).sum();
        if bytes + size > MOST_PATH_BYTES && !group.is_empty() {
            compare(root, std::mem::take(&mut group), &mut changes)?;
            bytes = 0;
        }
        bytes += size;
        group.push(key);
    }
    if !group.is_empty() {
        compare(root, group, &mut changes)?;
    }

    // The files to look at now: those some turn changed and left in place, and still there.
    let left: Vec<String> = changes
        .values()
        .flat_map(|turn| turn.iter())
        .filter(|(_, change)| !change.deleted)
        .map(|(path, _)| path.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let on_disk = if left.is_empty() {
        Vec::new()
    } else if let Some(known) = known_sizes {
        match known {
            Ok(sizes) => {
                if left.iter().all(|p| sizes.contains_key(p)) {
                    left.iter()
                        .map(|p| sizes.get(p).is_some_and(Option::is_some))
                        .collect()
                } else {
                    files_on_disk(root, &left)
                }
            }
            Err(_) => vec![false; left.len()],
        }
    } else {
        files_on_disk(root, &left)
    };
    let present: Vec<&str> = left
        .iter()
        .zip(on_disk)
        .filter(|(_, there)| *there)
        .map(|(path, _)| path.as_str())
        .collect();
    let mut now: HashMap<&str, (String, Option<String>)> = HashMap::new();
    if !present.is_empty() {
        let mut committed = String::new();
        for path in &present {
            committed.extend(["HEAD:./", path, "\n"]);
        }
        let committed = run(
            root,
            None,
            &["cat-file", "--batch-check=%(objectname)"],
            Some(committed.as_bytes()),
        )?;
        let committed = String::from_utf8_lossy(&committed.stdout);
        let mut committed = committed.lines();
        for (path, blob) in present.iter().zip(blobs_now(root, &present)) {
            let head = committed.next().unwrap_or_default().to_string();
            now.insert(path, (head, blob));
        }
    }

    Ok(keys
        .iter()
        .map(|key| {
            if key.paths.is_empty() {
                return Some(Vec::new());
            }
            let turn = changes.get(key)?;
            let file = |path: &String| {
                let change = turn.get(path);
                let state = match (change, now.get(path.as_str())) {
                    (None, _) => TurnFileState::Unchanged,
                    (Some(change), _) if change.deleted => TurnFileState::Deleted,
                    (_, None) => TurnFileState::Deleted,
                    (Some(change), Some((_, Some(blob)))) if change.before == *blob => {
                        TurnFileState::Reverted
                    }
                    (_, Some((head, Some(blob)))) if head == blob => TurnFileState::Committed,
                    _ => TurnFileState::Uncommitted,
                };
                TurnFile {
                    path: path.clone(),
                    additions: change.map_or(0, |c| c.additions),
                    deletions: change.map_or(0, |c| c.deletions),
                    state,
                }
            };
            Some(key.paths.iter().map(file).collect())
        })
        .collect())
}

/// The turn's diff of one project-relative file, in `git diff` form.
///
/// # Errors
///
/// Returns an error when `git diff` between the turn's snapshots fails.
pub fn turn_file_diff(root: &str, turn: &TurnTrees, path: &str) -> Result<String, Error> {
    git(
        root,
        &[
            "diff",
            "--no-color",
            "--relative",
            &turn.before,
            &turn.after,
            "--",
            path,
        ],
    )
}
