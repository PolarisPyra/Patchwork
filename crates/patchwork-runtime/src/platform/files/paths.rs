//! Paths on the user's machine: the home folder, resolving a path the user or an agent typed, and
//! writing a private file.

use crate::platform::Error;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The user's home folder. On Windows this is the profile folder the system reports, where the
/// agent CLIs keep their settings, not a `HOME` that Git Bash or MSYS may have set elsewhere.
#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    ::dirs::home_dir()
}

/// `path` resolved against the root, with `.` and `..` folded away.
#[must_use]
pub fn resolve(root: &Path, path: &str) -> PathBuf {
    let path = path.trim();
    let expanded = if path == "~" {
        home_dir().unwrap_or_default()
    } else if let Some(rest) = path
        .strip_prefix("~/")
        .or_else(|| cfg!(windows).then(|| path.strip_prefix(r"~\")).flatten())
    {
        home_dir().unwrap_or_default().join(rest)
    } else {
        PathBuf::from(path)
    };
    let joined = if expanded.is_absolute() {
        expanded
    } else {
        root.join(expanded)
    };
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                // The system follows a link before it steps up from it, so the step is taken
                // from where the link leads: `link/..` is the folder above the link's target,
                // not the folder the link is in.
                if out.is_symlink()
                    && let Ok(target) = canonicalize(&out)
                {
                    out = target;
                }
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// `path` made absolute, with its links followed, written as the user writes it.
///
/// On Windows the system gives a resolved path the `\\?\` prefix, as in `\\?\C:\Users`, which
/// Patchwork never shows or keeps; the path comes back as `C:\Users`, and a network one as
/// `\\server\share`. Elsewhere this is [`std::fs::canonicalize`].
///
/// # Errors
///
/// Returns an error when `path` does not exist or cannot be read.
pub fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let resolved = std::fs::canonicalize(path)?;
    Ok(without_verbatim(&resolved).map_or(resolved, PathBuf::from))
}

/// `path` without the `\\?\` prefix Windows gives a resolved path, or `None` when it has none.
#[must_use]
pub fn without_verbatim(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let rest = text.strip_prefix(r"\\?\")?;
    if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case(r"UNC\") {
        return Some(format!(r"\\{}", &rest[4..]));
    }
    (rest.as_bytes().get(1) == Some(&b':')).then(|| rest.to_string())
}

/// `path` with the links in it followed, as far as it exists. A path a link leads out of its
/// folder is then seen where it really is.
#[must_use]
pub fn real(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(real) = canonicalize(existing) {
            return rest.iter().rev().fold(real, |path, part| path.join(part));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                existing = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Whether `path`, resolved against the root, is in the root's folder once links are followed.
#[must_use]
pub fn is_inside(root: &Path, path: &str) -> bool {
    real(&resolve(root, path)).starts_with(real(root))
}

/// `rel` under the folder `root` with the links in its folders followed but not its own, so a
/// link names the link and not what it leads to: what deleting it should delete.
///
/// # Errors
///
/// Returns an error when `root` or the folder `rel` is in does not exist, or `rel` is outside
/// `root` or names `root` itself.
pub fn entry_inside(root: &Path, rel: &str) -> Result<PathBuf, Error> {
    let rel = Path::new(rel.trim_start_matches(['/', '\\']));
    let Some(name) = rel.file_name() else {
        return Err(Error::OutsideProject);
    };
    let root = canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
    let folder = root.join(rel.parent().unwrap_or(Path::new("")));
    let folder = canonicalize(&folder).map_err(|e| format!("{}: {e}", rel.display()))?;
    if folder.starts_with(&root) {
        Ok(folder.join(name))
    } else {
        Err(Error::OutsideProject)
    }
}

/// Makes the folder `dir` and those it is in, when they are not there yet.
///
/// # Errors
///
/// Returns an error naming `dir` when it cannot be made.
pub fn make_folder(dir: &Path) -> Result<(), Error> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("could not make {}: {e}", dir.display()).into())
}

/// Moves the file, link or folder at `path` to the system's Trash, where the user can get it back.
///
/// # Errors
///
/// Returns an error when the system has no Trash for the disk `path` is on, or refuses the move.
pub fn move_to_trash(path: &Path) -> Result<(), Error> {
    trash::delete(path).map_err(|e| format!("{}: {e}", path.display()).into())
}

/// The lines in the file at `path`, as git counts a new file's.
///
/// A last line without a newline counts, and a binary file, one with a NUL in its first 8000
/// bytes, counts 0. A link counts as the one line git keeps for it and is not followed; anything
/// else that is not a file counts 0. The file is read a piece at a time, so a large one is not
/// held in memory.
#[must_use]
pub fn count_lines(path: &Path) -> u32 {
    use std::io::Read;
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 1;
    }
    if !meta.is_file() {
        return 0;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return 0;
    };
    let mut buf = vec![0; 64 * 1024];
    let (mut lines, mut read, mut last) = (0, 0, b'\n');
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return 0,
        };
        let chunk = &buf[..n];
        if read < 8000 && chunk[..n.min(8000 - read)].contains(&0) {
            return 0;
        }
        #[expect(
            clippy::naive_bytecount,
            reason = "counted once per changed file, not worth a dependency"
        )]
        let newlines = chunk.iter().filter(|&&b| b == b'\n').count();
        lines += newlines;
        read += n;
        last = chunk.last().copied().unwrap_or(last);
    }
    u32::try_from(lines + usize::from(last != b'\n')).unwrap_or(u32::MAX)
}

/// Whether `name` is a single safe file or folder name across platforms, rejecting path
/// separators, ASCII control characters, trailing spaces or dots, and Windows reserved device
/// names.
#[must_use]
pub fn is_valid_entry_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.ends_with([' ', '.'])
        && !name.bytes().any(|b| b < 0x20 || b == 0x7f)
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !is_windows_reserved_name(name)
}

/// Whether `name` can be a file's name as it is: not hidden, and without a path separator, control
/// character, or name Windows refuses.
#[must_use]
pub fn is_plain_file_name(name: &str) -> bool {
    !name.starts_with('.') && is_valid_entry_name(name)
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name);
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Whether `error` is a transient Windows access, sharing, or lock refusal from antivirus or the
/// search indexer briefly holding a file open.
#[must_use]
pub fn is_windows_busy(error: &std::io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)))
}

/// Writes `text` through a temporary file, readable only by the user.
///
/// On Windows an antivirus or the search indexer opens a file the moment it is written, and
/// the move over the old file is then refused for a moment. The move is tried a few times, and a
/// file that still cannot be replaced is written where it is instead.
///
/// # Errors
///
/// Returns an error when the file cannot be written.
pub fn write_private(path: &Path, text: &str) -> Result<(), Error> {
    /// Counts the temporary files of this process, so two writers never share one.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().ok_or("No config folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let tmp = PathBuf::from(tmp);
    let moved = write_new(&tmp, text).and_then(|()| replace(&tmp, path));
    let Err(error) = moved else { return Ok(()) };
    let _ = std::fs::remove_file(&tmp);
    // Only a refusal: after a full disk, writing in place would cut the old file short.
    if is_windows_busy(&error) && write_new(path, text).is_ok() {
        return Ok(());
    }
    Err(format!("Could not write {}: {error}", path.display()).into())
}

/// Adds `text` to the end of the file at `path` and waits for it to reach the disk.
///
/// Costs only what is added, where `write_private` writes the whole file again. A crash can leave
/// `text` cut short at the end, so the reader must tell a cut-off end from the rest.
///
/// # Errors
///
/// Returns an error when the file does not exist or cannot be written.
pub fn append_private(path: &Path, text: &str) -> Result<(), Error> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_data()
        })
        .map_err(|e| format!("Could not write {}: {e}", path.display()).into())
}

/// Writes `text` to `path` and waits for it to reach the disk. A new file is the user's alone.
fn write_new(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// Moves `tmp` over `path`, trying again for a third of a second while Windows refuses it.
pub fn replace(tmp: &Path, path: &Path) -> std::io::Result<()> {
    let tries = if cfg!(windows) { 6 } else { 1 };
    let mut wait = Duration::from_millis(10);
    for _ in 1..tries {
        match std::fs::rename(tmp, path) {
            Err(e) if is_windows_busy(&e) => {
                std::thread::sleep(wait);
                wait *= 2;
            }
            done => return done,
        }
    }
    std::fs::rename(tmp, path)
}

/// The JSON file at `path`, or the default when there is none. A file that does not parse is kept
/// as `<name>.bad` before the default is used, so the next save cannot lose what it held.
#[must_use]
pub fn read_json_or_default<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(text) = std::fs::read_to_string(path) else {
        return T::default();
    };
    match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(e) => {
            let mut bad = path.as_os_str().to_owned();
            bad.push(".bad");
            let kept = std::fs::copy(path, &bad).is_ok();
            log::warn!(
                path:% = path.display(),
                error:% = e,
                kept = if kept {
                    "; a copy was kept beside it as .bad"
                } else {
                    ""
                };
                "{{path}} is not valid JSON ({{error}}){{kept}}"
            );
            T::default()
        }
    }
}
