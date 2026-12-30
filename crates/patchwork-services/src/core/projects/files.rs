//! Project folders and the files in them: creating, resolving, and reading. All functions are
//! blocking.

use crate::core::Error;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::core::source_control::run_git as git;
use crate::core::projects::Project;
use crate::core::system::{new_id, ssh};

/// Largest file `read_file` returns.
const MAX_READ_BYTES: u64 = 30 * 1024 * 1024;

pub(crate) fn make_project(path: &str) -> Result<Project, Error> {
    if let Some(at) = ssh::split(path) {
        let dir = ssh::fs::canonical_dir(at.host, at.path)?;
        let name = dir
            .rsplit('/')
            .find(|s| !s.is_empty())
            .unwrap_or(at.host)
            .to_string();
        return Ok(Project {
            id: new_id(),
            name,
            path: ssh::root(at.host, &dir),
            pinned: false,
            archived_at: None,
        });
    }
    let canonical = crate::core::system::files::paths::canonicalize(path)
        .map_err(|e| format!("Cannot open {path}: {e}"))?;
    if !canonical.is_dir() {
        return Err(format!("{path} is not a folder").into());
    }
    let name = canonical
        .file_name()
        .unwrap_or(canonical.as_os_str())
        .to_string_lossy()
        .into_owned();
    Ok(Project {
        id: new_id(),
        name,
        path: canonical.to_string_lossy().into_owned(),
        pinned: false,
        archived_at: None,
    })
}

pub(crate) fn create_project_dir(parent: &str, name: &str) -> Result<Project, Error> {
    let name = name.trim();
    if !crate::core::system::files::paths::is_valid_entry_name(name) {
        return Err("Project name must be a valid single folder name".into());
    }
    if let Some(at) = ssh::split(parent) {
        let dir = ssh::fs::create_dir(at.host, at.path, name)?;
        let root = ssh::root(at.host, &dir);
        git(&root, &["init", "-b", "main"])?;
        return make_project(&root);
    }
    let parent = crate::core::system::files::paths::canonicalize(parent)
        .map_err(|e| format!("Cannot open {parent}: {e}"))?;
    if !parent.is_dir() {
        return Err(format!("{} is not a folder", parent.display()).into());
    }
    let dir = parent.join(name);
    if dir.exists() {
        let empty = dir.is_dir()
            && std::fs::read_dir(&dir)
                .map_err(|e| e.to_string())?
                .next()
                .is_none();
        if !empty {
            return Err(format!("{} already exists and is not empty", dir.display()).into());
        }
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let root = dir.to_string_lossy().into_owned();
    git(&root, &["init", "-b", "main"])?;
    make_project(&root)
}

/// Joins `rel` onto the project root and rejects anything that resolves outside it.
///
/// # Errors
///
/// Returns an error when the root or the joined path does not exist, or the path resolves outside
/// the project.
pub fn resolve_inside(root: &str, rel: &str) -> Result<PathBuf, Error> {
    if let Some(at) = ssh::split(root) {
        let path = ssh::fs::resolve_inside(at.host, at.path, rel)?;
        return Ok(PathBuf::from(ssh::root(at.host, &path)));
    }
    let root = crate::core::system::files::paths::canonicalize(root).map_err(|e| e.to_string())?;
    let path = crate::core::system::files::paths::canonicalize(root.join(rel))
        .map_err(|e| format!("{rel}: {e}"))?;
    if path.starts_with(&root) {
        Ok(path)
    } else {
        Err(Error::OutsideProject)
    }
}

/// Fetches the remote helper's [`ssh::fs::sizes`] map for `rels` in one round trip when `root` is
/// on an SSH host, or returns `None` for a local project.
#[must_use]
pub fn remote_file_sizes(
    root: &str,
    rels: &[String],
) -> Option<Result<HashMap<String, Option<u64>>, Error>> {
    let at = ssh::split(root)?;
    if rels.is_empty() {
        return Some(Ok(HashMap::new()));
    }
    Some(
        ssh::fs::sizes(at.host, at.path, rels)
            .map(|sizes| rels.iter().cloned().zip(sizes).collect()),
    )
}

/// The paths of `rels` that no longer exist in the project. A broken link still exists.
#[must_use]
pub fn missing_files(root: &str, rels: &[String]) -> Vec<String> {
    missing_files_with_sizes(root, rels, None)
}

/// Like [`missing_files`], reusing a pre-fetched remote `sizes` result when provided so callers
/// do not repeat `Request::Sizes` over SSH.
#[must_use]
pub fn missing_files_with_sizes(
    root: &str,
    rels: &[String],
    known_sizes: Option<&Result<HashMap<String, Option<u64>>, Error>>,
) -> Vec<String> {
    if let Some(known) = known_sizes {
        // A host that cannot be reached says nothing is gone, rather than everything.
        let Ok(sizes) = known else {
            return Vec::new();
        };
        return rels
            .iter()
            .filter(|rel| sizes.get(rel.as_str()).is_some_and(Option::is_none))
            .cloned()
            .collect();
    }
    if let Some(at) = ssh::split(root) {
        // A host that cannot be reached says nothing is gone, rather than everything.
        let sizes = ssh::fs::sizes(at.host, at.path, rels).unwrap_or_default();
        return rels
            .iter()
            .zip(sizes)
            .filter(|(_, size)| size.is_none())
            .map(|(rel, _)| rel.clone())
            .collect();
    }
    rels.iter()
        .filter(|rel| std::fs::symlink_metadata(Path::new(root).join(rel)).is_err())
        .cloned()
        .collect()
}

/// The text of the project file `rel`, or of any file on this machine named by its full path,
/// such as one an agent wrote outside a local project.
///
/// # Errors
///
/// Returns an error when the path is outside the project, is not a file, cannot be read, is larger
/// than 30 MB, or is binary.
pub fn read_file(root: &str, rel: &str) -> Result<String, Error> {
    let bytes = if ssh::split(root).is_none() && Path::new(rel).is_absolute() {
        read_local(Path::new(rel), MAX_READ_BYTES)?
    } else {
        read_bytes(root, rel, MAX_READ_BYTES)?
    };
    if bytes.len() as u64 > MAX_READ_BYTES {
        return Err("File is larger than 30 MB".into());
    }
    if bytes.contains(&0) {
        return Err("Binary file".into());
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Writes `text` over the project file `rel`, or over a file on this machine named by its full
/// path, as [`read_file`] reads them.
///
/// # Errors
///
/// Returns an error when the project is on a remote host, the path resolves outside the project,
/// or the file cannot be written.
pub fn write_file(root: &str, rel: &str, text: &str) -> Result<(), Error> {
    if ssh::split(root).is_some() {
        return Err("Files in a remote project can't be saved here".into());
    }
    let path = if Path::new(rel).is_absolute() {
        PathBuf::from(rel)
    } else {
        resolve_inside(root, rel)?
    };
    std::fs::write(&path, text).map_err(|e| format!("Couldn't save {rel}. {e}").into())
}

/// The bytes of the project file `rel`, text or not, reading at most one byte past `limit` so a
/// caller can tell a file over it from one that fits.
///
/// # Errors
///
/// Returns an error when the path is outside the project, is not a file, or cannot be read.
pub(crate) fn read_bytes(root: &str, rel: &str, limit: u64) -> Result<Vec<u8>, Error> {
    if let Some(at) = ssh::split(root) {
        return ssh::fs::read_inside(at.host, at.path, rel, limit);
    }
    read_local(&resolve_inside(root, rel)?, limit)
}

fn read_local(path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    if !path.is_file() {
        return Err(format!("{} is not a file", path.display()).into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}
