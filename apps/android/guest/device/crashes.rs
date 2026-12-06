//! The crash log kept on the phone: each panic is written to a file in the app's data folder, and
//! Settings' Copy diagnostics adds it. Nothing sends it anywhere.

// Rust guideline compliant 2026-10-09

use std::backtrace::Backtrace;
use std::path::{Path, PathBuf};
use std::sync::Once;

use gpui::{App, Global};

/// The file in the app's data folder that keeps the crash log.
const CRASH_FILE: &str = "crashes.log";

/// How much of the log is kept: the newest crashes, up to this many bytes.
const KEPT_BYTES: usize = 32 * 1024;

/// Where the crash log is, for Settings to read.
pub(crate) struct CrashLog(PathBuf);

impl Global for CrashLog {}

/// Whether the crash log's panic hook is set, which happens once however often the app starts.
static HOOKED: Once = Once::new();

/// Writes each panic to the crash log in `dir`, after the panic hook already set runs.
pub(crate) fn keep(dir: &Path, cx: &mut App) {
    let path = dir.join(CRASH_FILE);
    cx.set_global(CrashLog(path.clone()));
    HOOKED.call_once(|| hook(path));
}

fn hook(path: PathBuf) {
    let earlier = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        earlier(panic);
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let thread = std::thread::current();
        let entry = entry(
            at,
            thread.name().unwrap_or("unnamed"),
            &panic.to_string(),
            &Backtrace::force_capture().to_string(),
        );
        let kept = std::fs::read_to_string(&path).unwrap_or_default();
        if let Err(error) = std::fs::write(&path, appended(&kept, &entry, KEPT_BYTES)) {
            log::error!("could not keep the crash: {error}");
        }
    }));
}

/// The crash log, or none when nothing has crashed.
pub(crate) fn read(cx: &App) -> Option<String> {
    let CrashLog(path) = cx.try_global::<CrashLog>()?;
    std::fs::read_to_string(path)
        .ok()
        .filter(|log| !log.trim().is_empty())
}

/// One crash as the log keeps it: when, on which thread, the panic, and where it came from.
fn entry(at_secs: u64, thread: &str, panic: &str, backtrace: &str) -> String {
    format!("crash at {at_secs} on {thread}\n{panic}\n{backtrace}\n")
}

/// `kept` with `entry` after it, dropping the oldest crashes until it fits in `limit` bytes.
fn appended(kept: &str, entry: &str, limit: usize) -> String {
    let mut log = format!("{kept}{entry}");
    while log.len() > limit {
        let Some(next) = log.find("\ncrash at ").map(|i| i + 1) else {
            let cut = log.len() - limit;
            let start = (cut..log.len())
                .find(|&i| log.is_char_boundary(i))
                .unwrap_or(log.len());
            return log[start..].to_string();
        };
        log.drain(..next);
    }
    log
}
