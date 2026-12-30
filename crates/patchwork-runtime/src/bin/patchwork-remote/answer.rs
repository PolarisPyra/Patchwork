//! The helper's side of [`patchwork_runtime::platform::ssh::op`]: answering a request about this machine's folders.

use patchwork_runtime::platform::{Error, Locked};
use std::collections::BTreeMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::Serialize;

use patchwork_runtime::platform::ssh::Spec;
use patchwork_runtime::platform::ssh::op::{Ran, Reply, Request, Survey};

/// Answers the request on stdin with a reply on stdout, and returns the exit code.
#[must_use]
pub fn answer() -> i32 {
    let mut input = Vec::new();
    let reply = match std::io::stdin().read_to_end(&mut input) {
        Ok(_) => reply_to(&input),
        Err(e) => Reply::Failed(format!("Unreadable request: {e}")),
    };
    let Ok(body) = serde_json::to_vec(&reply) else {
        return 1;
    };
    let mut out = std::io::stdout().lock();
    if out.write_all(&body).and_then(|()| out.flush()).is_err() {
        return 1;
    }
    0
}

/// Answers each line of stdin, a request, with a line on stdout, until stdin closes, and returns
/// the exit code. Patchwork keeps a few of these running per host.
#[must_use]
pub fn answer_all() -> i32 {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().split(b'\n') {
        let Ok(line) = line else {
            return 1;
        };
        let Ok(mut body) = serde_json::to_vec(&reply_to(&line)) else {
            return 1;
        };
        body.push(b'\n');
        if out.write_all(&body).and_then(|()| out.flush()).is_err() {
            return 1;
        }
    }
    0
}

/// The reply to the request `input` holds as JSON.
fn reply_to(input: &[u8]) -> Reply {
    match serde_json::from_slice::<Request>(input) {
        Ok(request) => match handle(request) {
            Ok(value) => Reply::Done(value),
            Err(Error::OutsideProject) => Reply::Outside,
            Err(e) => Reply::Failed(e.to_string()),
        },
        Err(e) => Reply::Failed(format!("Unreadable request: {e}")),
    }
}

fn handle(request: Request) -> Result<serde_json::Value, Error> {
    match request {
        Request::Ping => json(patchwork_runtime::platform::VERSION),
        Request::CanonicalDir { path } => json(dir(&home_path(&path))?),
        Request::MakeDirs { path } => {
            let path = home_path(&path);
            std::fs::create_dir_all(&path)
                .map_err(|e| format!("Cannot create {}: {e}", path.display()))?;
            json(dir(&path)?)
        }
        Request::CreateDir { parent, name } => json(create_dir(&parent, &name)?),
        Request::Resolve { dir, rel } => json(portable(&inside(&dir, &rel)?)),
        Request::Read { dir, rel, max } => json(read(&dir, &rel, max)?),
        Request::Remove { dir, rel } => {
            remove_one(&dir, &rel)?;
            json(())
        }
        Request::RemoveMany { dir, rels } => {
            for rel in &rels {
                remove_one(&dir, rel)?;
            }
            json(())
        }
        Request::Sizes { dir, rels } => json(sizes(&dir, &rels)),
        Request::LineCounts { dir, rels } => json(line_counts(&dir, &rels)),
        Request::Browse { path } => json(browse(path.as_deref())?),
        Request::Stage { spec } => json(stage(&spec)?),
        Request::Survey {
            dir,
            names,
            programs,
            read,
            max,
        } => json(survey(&dir, &names, &programs, &read, max)),
        Request::Poll { dir } => json(poll(&dir)),
        Request::Wait { dir, known, wait } => json(wait_for_change(&dir, known.as_ref(), wait)),
        Request::Run { spec, input } => json(run(&spec, input.as_deref())?),
        Request::Snapshot { dir } => json(snapshot(&dir)?),
        Request::TouchedTree { dir, before, paths } => json(touched_tree(&dir, &before, &paths)?),
        Request::Prune => json(prune()?),
    }
}

fn json(value: impl Serialize) -> Result<serde_json::Value, Error> {
    serde_json::to_value(value).map_err(|e| e.to_string().into())
}

/// `path` as Patchwork writes paths on every host: forward slashes, and on Windows without the
/// `\\?\` prefix a resolved path carries.
#[must_use]
pub fn portable(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        let text = patchwork_runtime::platform::files::paths::without_verbatim(path)
            .unwrap_or_else(|| text.to_string());
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// The folder the helper keeps its files in: the one above the `bin` folder it runs from.
pub fn base() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.parent()?.to_path_buf())
}

/// `path`, taken from the home folder when it is relative or starts with `~`.
fn home_path(path: &str) -> PathBuf {
    let home =
        patchwork_runtime::platform::files::paths::home_dir().unwrap_or_else(|| PathBuf::from("/"));
    match path.trim() {
        "" | "~" => home,
        p => patchwork_runtime::platform::files::paths::resolve(&home, p),
    }
}

/// The folder `path` with its links resolved, as a portable path.
fn dir(path: &Path) -> Result<String, Error> {
    let real = path
        .canonicalize()
        .map_err(|e| format!("{} is not a folder: {e}", path.display()))?;
    if !real.is_dir() {
        return Err(format!("{} is not a folder", path.display()).into());
    }
    Ok(portable(&real))
}

/// `rel` under canonical `root` with its links resolved; [`Error::OutsideProject`] when it leaves
/// `root`.
fn inside_root(root: &Path, rel: &str) -> Result<PathBuf, Error> {
    let path = root
        .join(rel.trim_start_matches('/'))
        .canonicalize()
        .map_err(|e| format!("{rel}: {e}"))?;
    if path == root || !path.starts_with(root) {
        return Err(Error::OutsideProject);
    }
    Ok(path)
}

/// `rel` under `dir` with its links resolved; [`Error::OutsideProject`] when it leaves `dir`.
fn inside(dir: &str, rel: &str) -> Result<PathBuf, Error> {
    let root = Path::new(dir)
        .canonicalize()
        .map_err(|e| format!("{dir}: {e}"))?;
    inside_root(&root, rel)
}

fn create_dir(parent: &str, name: &str) -> Result<String, Error> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err(format!("{name} is not a folder name").into());
    }
    let parent = Path::new(parent)
        .canonicalize()
        .map_err(|e| format!("{parent} is not a folder: {e}"))?;
    let path = parent.join(name);
    if path.exists() {
        let empty = std::fs::read_dir(&path).is_ok_and(|mut d| d.next().is_none());
        if !empty {
            return Err(format!("{} already exists and is not empty", portable(&path)).into());
        }
    }
    std::fs::create_dir_all(&path)
        .map_err(|e| format!("Cannot create {}: {e}", portable(&path)))?;
    dir(&path)
}

fn remove_one(dir: &str, rel: &str) -> Result<(), Error> {
    // Gone already counts as done: a request whose reply was lost is sent again.
    let joined = Path::new(dir).join(rel.trim_start_matches('/'));
    if std::fs::symlink_metadata(&joined).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return Ok(());
    }
    // A link is deleted itself, never what it leads to.
    let path = patchwork_runtime::platform::files::paths::entry_inside(Path::new(dir), rel)?;
    match std::fs::remove_file(&path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(format!("Cannot delete {rel}: {e}").into())
        }
        _ => Ok(()),
    }
}

fn read(dir: &str, rel: &str, max: u64) -> Result<String, Error> {
    let path = inside(dir, rel)?;
    if !path.is_file() {
        return Err(format!("{rel} is not a file").into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .and_then(|f| f.take(max + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{rel}: {e}"))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn sizes(dir: &str, rels: &[String]) -> Vec<Option<u64>> {
    let base = Path::new(dir);
    let root = base.canonicalize().ok();
    rels.iter()
        .map(|rel| {
            std::fs::symlink_metadata(base.join(rel)).ok()?;
            Some(
                root.as_deref()
                    .and_then(|root| inside_root(root, rel).ok())
                    .and_then(|p| std::fs::metadata(p).ok())
                    .filter(std::fs::Metadata::is_file)
                    .map_or(0, |m| m.len()),
            )
        })
        .collect()
}

fn line_counts(dir: &str, rels: &[String]) -> Vec<u32> {
    rels.iter()
        .map(|rel| {
            patchwork_runtime::platform::files::paths::entry_inside(Path::new(dir), rel)
                .map_or(0, |path| {
                    patchwork_runtime::platform::files::paths::count_lines(&path)
                })
        })
        .collect()
}

fn browse(
    path: Option<&str>,
) -> Result<patchwork_runtime::platform::files::browse::DirListing, Error> {
    let mut listing = patchwork_runtime::platform::files::browse::browse(path)?;
    let fix = |p: &mut String| *p = portable(Path::new(p.as_str()));
    fix(&mut listing.path);
    if let Some(parent) = &mut listing.parent {
        fix(parent);
    }
    for entry in &mut listing.entries {
        fix(&mut entry.path);
    }
    Ok(listing)
}

/// Writes `spec` where only this user can read it, under the helper's own folder, and returns
/// the name `--remote-exec` takes.
fn stage(spec: &patchwork_runtime::platform::ssh::Spec) -> Result<String, Error> {
    let dir = base()
        .ok_or("The helper cannot find its folder")?
        .join("run");
    crate::serve::make_dir(&dir)?;
    let id = patchwork_runtime::platform::new_id();
    let path = dir.join(format!("{id}.json"));
    let body = serde_json::to_vec(spec).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    };
    options
        .open(&path)
        .and_then(|mut f| f.write_all(&body))
        .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;
    Ok(id)
}

fn survey(dir: &str, names: &[String], programs: &[String], read: &[String], max: u64) -> Survey {
    let dir = Path::new(dir);
    let mut found = Survey::default();
    for name in names {
        let path = dir.join(name);
        if path.is_file() {
            found.files.push(name.clone());
        } else if path.is_dir() {
            found.dirs.push(name.clone());
        }
    }
    found.programs = programs
        .iter()
        .filter(|p| patchwork_runtime::platform::find_program(p).is_some())
        .cloned()
        .collect();
    found.texts = read
        .iter()
        .map(|name| {
            let mut bytes = Vec::new();
            std::fs::File::open(dir.join(name))
                .and_then(|f| f.take(max).read_to_end(&mut bytes))
                .ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        })
        .collect();
    found
}

/// Resolved paths of programs on this host's `PATH`, kept so repeated `git` and `Run` calls
/// do not rescan `PATH` on every invocation.
static PROGRAMS: Mutex<BTreeMap<String, PathBuf>> = Mutex::new(BTreeMap::new());

/// The program `name` on this host's `PATH`, cached after its first successful lookup.
pub fn find_program(name: &str) -> Option<PathBuf> {
    if let Some(path) = PROGRAMS.locked().get(name) {
        return Some(path.clone());
    }
    refresh_program(name)
}

/// Resolves `name` anew on this host's `PATH` and updates the cache.
fn refresh_program(name: &str) -> Option<PathBuf> {
    let found = patchwork_runtime::platform::find_program(name);
    let mut cache = PROGRAMS.locked();
    match &found {
        Some(path) => {
            cache.insert(name.to_string(), path.clone());
        }
        None => {
            cache.remove(name);
        }
    }
    found
}

fn git_command(
    program: &Path,
    dir: &str,
    args: &[&str],
    index: Option<&Path>,
    no_optional_locks: bool,
) -> std::process::Command {
    let mut cmd = patchwork_runtime::platform::host_command(program);
    // Paths past Windows' 260 characters, as deep `node_modules` folders have, work on a
    // Windows host too. Git elsewhere has no such limit, and ignores it.
    cmd.args(["-c", "core.longpaths=true"])
        .args(args)
        .current_dir(dir);
    if no_optional_locks {
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
    }
    if let Some(index) = index {
        cmd.env("GIT_INDEX_FILE", index)
            .env("GIT_LITERAL_PATHSPECS", "1");
    }
    cmd
}

/// `git` with `args` in `dir`, found where the user's shell would find it.
fn git(dir: &str, args: &[&str], index: Option<&Path>) -> Result<String, Error> {
    git_io_with(dir, args, index, None, false)
}

/// Read-only `git` invocation with `GIT_OPTIONAL_LOCKS=0` so polling never contends on
/// `.git/index.lock`.
fn git_read_only(dir: &str, args: &[&str]) -> Result<String, Error> {
    git_io_with(dir, args, None, None, true)
}

/// `git` with `args` in `dir` and optional `input` written to stdin while output is read.
fn git_io(
    dir: &str,
    args: &[&str],
    index: Option<&Path>,
    input: Option<&[u8]>,
) -> Result<String, Error> {
    git_io_with(dir, args, index, input, false)
}

fn git_io_with(
    dir: &str,
    args: &[&str],
    index: Option<&Path>,
    input: Option<&[u8]>,
    no_optional_locks: bool,
) -> Result<String, Error> {
    let run_with = |program: &Path| -> std::io::Result<std::process::Output> {
        let mut cmd = git_command(program, dir, args, index, no_optional_locks);
        if let Some(input) = input {
            let mut child = cmd
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            std::thread::scope(|scope| {
                if let Some(mut stdin) = child.stdin.take() {
                    scope.spawn(move || {
                        let _ = stdin.write_all(input);
                    });
                }
                child.wait_with_output()
            })
        } else {
            cmd.stdin(Stdio::null()).output()
        }
    };
    let program = find_program("git").ok_or("git is not installed")?;
    let out = match run_with(&program) {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let refreshed = refresh_program("git").ok_or("git is not installed")?;
            if refreshed == program {
                return Err(format!("Could not run git: {e}").into());
            }
            run_with(&refreshed).map_err(|e| format!("Could not run git: {e}"))?
        }
        Err(e) => return Err(format!("Could not run git: {e}").into()),
    };
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        return Err(said.trim().to_string().into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn poll(dir: &str) -> BTreeMap<String, String> {
    let listed = git_read_only(dir, &["ls-files", "-z", "-m", "-o", "--exclude-standard"])
        .unwrap_or_default();
    let mut state = BTreeMap::new();
    for rel in listed
        .split('\0')
        .filter(|r| !r.is_empty())
        .chain([".git/HEAD", ".git/index"])
    {
        let Ok(meta) = std::fs::metadata(Path::new(dir).join(rel)) else {
            continue;
        };
        let (secs, nanos) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
        state.insert(rel.to_string(), format!("{secs}.{nanos}.{}", meta.len()));
    }
    if let Ok(head) = git_read_only(dir, &["rev-parse", "HEAD"]) {
        state.insert(".git/HEAD@".to_string(), head.trim().to_string());
    }
    state
}

/// How often [`wait_for_change`] looks at the folder.
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// The longest [`wait_for_change`] waits, whatever it is asked.
const MOST_WAIT: u64 = 120;

/// [`poll`] for `dir` once it differs from `known`, or after `wait` seconds; at once without
/// `known`.
fn wait_for_change(
    dir: &str,
    known: Option<&BTreeMap<String, String>>,
    wait: u64,
) -> BTreeMap<String, String> {
    let until = Instant::now() + Duration::from_secs(wait.min(MOST_WAIT));
    loop {
        let now = poll(dir);
        if known != Some(&now) || Instant::now() >= until {
            return now;
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Runs the command `spec` describes with `input`, base64, on its stdin, and returns how it
/// ended and what it printed. Its stdin is never the helper's own, which carries the requests.
fn run(spec: &Spec, input: Option<&str>) -> Result<Ran, Error> {
    let engine = base64::engine::general_purpose::STANDARD;
    let mut cmd = match crate::serve::command(spec) {
        Ok(cmd) => cmd,
        Err((said, code)) => {
            return Ok(Ran {
                code: Some(code),
                stderr: engine.encode(said),
                ..Ran::default()
            });
        }
    };
    let input = input
        .map(|text| engine.decode(text))
        .transpose()
        .map_err(|e| format!("Unreadable input: {e}"))?;
    let has_input = input.is_some();
    let spawn = |cmd: &mut std::process::Command| {
        cmd.stdin(if has_input {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    };
    let mut child = match spawn(&mut cmd) {
        Ok(child) => child,
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound && !spec.program.contains(['/', '\\']) =>
        {
            let Some(refreshed) = refresh_program(&spec.program) else {
                return Ok(Ran {
                    code: Some(127),
                    stderr: engine
                        .encode(format!("{} is not installed on this machine", spec.program)),
                    ..Ran::default()
                });
            };
            if refreshed.as_os_str() == cmd.get_program() {
                return Err(format!("Could not run {}: {e}", spec.program).into());
            }
            let mut retry = crate::serve::command_with(spec, refreshed);
            spawn(&mut retry).map_err(|e| format!("Could not run {}: {e}", spec.program))?
        }
        Err(e) => return Err(format!("Could not run {}: {e}", spec.program).into()),
    };
    // Written while the output is read: a command answers a long input as it reads it, and
    // with both pipes full each side would wait on the other.
    let out = std::thread::scope(|scope| {
        if let (Some(input), Some(mut stdin)) = (input.as_deref(), child.stdin.take()) {
            scope.spawn(move || {
                // A command that stopped reading says why in its own output.
                let _ = stdin.write_all(input);
            });
        }
        child.wait_with_output()
    })
    .map_err(|e| format!("Could not run {}: {e}", spec.program))?;
    Ok(Ran {
        code: out.status.code(),
        stdout: engine.encode(out.stdout),
        stderr: engine.encode(out.stderr),
    })
}

/// A temporary git index file outside `.git`, unlinked automatically on drop.
struct TempIndex(PathBuf);

impl TempIndex {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "patchwork-index-{}",
            patchwork_runtime::platform::new_id()
        )))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn snapshot(dir: &str) -> Result<String, Error> {
    let index_rel = git(dir, &["rev-parse", "--git-path", "index"], None)?;
    let index = Path::new(dir).join(index_rel.trim());
    let temp = TempIndex::new();
    if index.exists() {
        std::fs::copy(&index, temp.path()).map_err(|e| e.to_string())?;
    }
    git(dir, &["add", "-A"], Some(temp.path()))?;
    let tree = git(dir, &["write-tree"], Some(temp.path()))?;
    Ok(tree.trim().to_string())
}

fn touched_tree(dir: &str, before: &str, paths: &[String]) -> Result<String, Error> {
    if paths.is_empty() {
        return Ok(before.to_string());
    }
    let temp = TempIndex::new();
    git(dir, &["read-tree", before], Some(temp.path()))?;
    let names = paths.join("\n") + "\n";
    // check-ignore exits 1 when nothing is ignored.
    let ignored = git_io(
        dir,
        &["check-ignore", "--stdin"],
        Some(temp.path()),
        Some(names.as_bytes()),
    )
    .unwrap_or_default();
    let ignored: std::collections::HashSet<&str> = ignored.lines().collect();
    let kept: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|p| !ignored.contains(p))
        .collect();
    if kept.is_empty() {
        return Ok(before.to_string());
    }
    let nul_names = kept.join("\0") + "\0";
    git_io(
        dir,
        &["update-index", "--add", "--remove", "-z", "--stdin"],
        Some(temp.path()),
        Some(nul_names.as_bytes()),
    )?;
    let tree = git(dir, &["write-tree"], Some(temp.path()))?;
    Ok(tree.trim().to_string())
}

/// How long a helper copy no Patchwork has started stays before [`prune`] deletes it.
const UNUSED: std::time::Duration = std::time::Duration::from_secs(30 * 24 * 60 * 60);

/// How long a staged run spec stays before [`prune`] deletes it. `--remote-exec` reads and
/// removes one at once, so an older one is from a start that never happened, and may hold
/// forwarded credentials.
const STAGED: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Marks this helper as in use, then deletes the other helper copies beside it that no Patchwork
/// has started for [`UNUSED`], with their marks.
///
/// Each Patchwork version installs a helper named for its contents, so copies from older
/// versions pile up otherwise. A copy another running Patchwork still uses was marked when that
/// one started, and stays.
fn prune() -> Result<(), Error> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let mark = |exe: &Path| {
        let mut name = exe.as_os_str().to_owned();
        name.push(".used");
        PathBuf::from(name)
    };
    std::fs::write(mark(&me), b"").map_err(|e| format!("Cannot mark the helper used: {e}"))?;
    let Some(bin) = me.parent() else {
        return Ok(());
    };
    let entries = std::fs::read_dir(bin).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path == me
            || !name.starts_with("patchwork-remote-")
            || path.extension().is_some_and(|x| x == "used")
        {
            continue;
        }
        let used = std::fs::metadata(mark(&path))
            .or_else(|_| entry.metadata())
            .and_then(|m| m.modified());
        let stale = used
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > UNUSED);
        if stale && std::fs::remove_file(&path).is_ok() {
            let _ = std::fs::remove_file(mark(&path));
        }
    }
    let staged = base()
        .map(|b| b.join("run"))
        .and_then(|d| std::fs::read_dir(d).ok());
    for entry in staged.into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STAGED);
        if old && entry.path().extension().is_some_and(|x| x == "json") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    Ok(())
}
