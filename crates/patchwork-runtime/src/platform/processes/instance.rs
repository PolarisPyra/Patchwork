//! One Patchwork per data folder: how a second launch of the same app finds the one already
//! running and asks it to come forward, instead of opening beside it.
//!
//! The first Patchwork to open a data folder locks it (see `persistence`), and writes beside
//! the lock where it listens and which app it is. A launch that finds the folder locked by the
//! same app asks that one to show its window and exits. A different build, such as a
//! development build beside the installed app, is not the same app and opens as before.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{Value, json};

/// Locked by the first Patchwork to open the data folder, for as long as it runs.
pub const LOCK_FILE: &str = "patchwork.lock";
/// Unix domain socket beside the lock for sub-millisecond window wake requests.
#[cfg(unix)]
pub const WAKE_SOCKET: &str = "patchwork.sock";
/// Where the Patchwork holding the lock listens, and which app it is. It outlives that
/// Patchwork, so it is only believed while the lock is held.
const INSTANCE_FILE: &str = "patchwork.instance";

/// How long the running Patchwork has to answer. It answers at once unless it is hung, and a
/// launch that waited on a hung one would open nothing.
const ANSWER_WITHIN: Duration = Duration::from_secs(2);

/// The data folder this Patchwork holds the lock of, once it does.
static OWNED: OnceLock<PathBuf> = OnceLock::new();
/// Where this Patchwork's relay listens, as `{"port", "token"}`, once it does.
static LISTENING: OnceLock<Value> = OnceLock::new();

/// Which app this is: the `AppImage` it runs from, else its program file. Two launches of one
/// installed app share it; a development build does not share it with the installed app.
#[must_use]
pub fn identity() -> String {
    std::env::var("APPIMAGE")
        .ok()
        .filter(|path| !path.is_empty())
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let exe = crate::platform::files::paths::canonicalize(&exe).unwrap_or(exe);
            Some(exe.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
}

fn same_identity(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Removes the wake socket this Patchwork created, on clean shutdown.
pub fn cleanup_wake_socket() {
    #[cfg(unix)]
    if let Some(dir) = OWNED.get() {
        let _ = std::fs::remove_file(dir.join(WAKE_SOCKET));
    }
}

/// Notes that this Patchwork holds the lock on `data_dir`.
pub fn owns(data_dir: &Path) {
    let _ = OWNED.set(data_dir.to_path_buf());
    announce();
}

/// Notes where this Patchwork's relay listens.
pub fn listens(endpoint: &Value) {
    let _ = LISTENING.set(endpoint.clone());
    announce();
}

/// Writes where this Patchwork can be reached, once it both holds the lock and listens. The two
/// happen on different threads, in either order.
fn announce() {
    let (Some(dir), Some(endpoint)) = (OWNED.get(), LISTENING.get()) else {
        return;
    };
    let note = json!({
        "port": endpoint["port"],
        "token": endpoint["token"],
        "app": identity(),
    });
    if let Err(e) =
        crate::platform::files::paths::write_private(&dir.join(INSTANCE_FILE), &note.to_string())
    {
        log::warn!(error:% = e; "could not note where this Patchwork listens: {{error}}");
    }
}

#[cfg(unix)]
fn raise_via_socket(data_dir: &Path, app_identity: &str) -> Option<bool> {
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(data_dir.join(WAKE_SOCKET)).ok()?;
    let _ = stream.set_write_timeout(Some(ANSWER_WITHIN));
    let _ = stream.set_read_timeout(Some(ANSWER_WITHIN));
    writeln!(stream, "raise {app_identity}").ok()?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).ok()?;
    Some(answer.trim() == "raised")
}

/// Whether another Patchwork process already holds the lock on `data_dir`.
#[must_use]
pub fn is_running(data_dir: &Path) -> bool {
    std::fs::File::open(data_dir.join(LOCK_FILE)).is_ok_and(|lock| lock.try_lock().is_err())
}

/// Asks the Patchwork already running on `data_dir` to show its window, when it is this same
/// app. Whether it answered, in which case this launch has nothing left to do.
///
/// False when no Patchwork holds the folder, when the one that does is a different build, or
/// when it does not answer in time.
#[must_use]
pub fn raise_running(data_dir: &Path) -> bool {
    let app = identity();
    #[cfg(unix)]
    if let Some(handled) = raise_via_socket(data_dir, &app) {
        return handled;
    }
    let Ok(lock) = std::fs::File::open(data_dir.join(LOCK_FILE)) else {
        return false;
    };
    // Taking the lock means nobody holds it. It is let go at once, for the store to take.
    if lock.try_lock().is_ok() {
        return false;
    }
    let note = std::fs::read_to_string(data_dir.join(INSTANCE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let Some(note) = note.filter(|note| {
        note["app"]
            .as_str()
            .is_some_and(|stored| same_identity(stored, &app))
    }) else {
        return false;
    };
    let Some(port) = note["port"].as_u64().and_then(|p| u16::try_from(p).ok()) else {
        return false;
    };
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, ANSWER_WITHIN) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(ANSWER_WITHIN));
    let hello = json!({"token": note["token"], "raise": true});
    if writeln!(stream, "{hello}").is_err() {
        return false;
    }
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).is_ok() && answer.trim() == "raised"
}
