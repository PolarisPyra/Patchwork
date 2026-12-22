//! The processes running on the machine, and signals to them.
//!
//! They are read from the process table, and a signal reaches a process only while it is still
//! the one that was read, so a pid the system has since handed to another program is never hit.
//! On Windows the table is the system's process snapshot, and a process's start is when it was
//! created; a process Patchwork can't open, such as another user's, is not in it.

/// One running process, with when it started, which tells it apart from a later process given the
/// same pid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub pid: i32,
    pub ppid: i32,
    /// The session it belongs to, or 0 where the table does not say.
    pub sid: i32,
    /// When it started, in the table's own terms.
    pub started: String,
}

/// The process table at one moment, without processes that have exited and wait to be reaped.
#[derive(Debug)]
pub struct Snapshot(Vec<Process>);

impl Snapshot {
    /// The table now; None where it can't be read.
    pub fn read() -> Option<Snapshot> {
        read_all().map(Snapshot)
    }

    /// `pid` and every process it started, and theirs.
    #[must_use]
    pub fn tree(&self, pid: i32) -> Vec<Process> {
        let mut found: Vec<Process> = self.0.iter().filter(|p| p.pid == pid).cloned().collect();
        let mut parents = vec![pid];
        while let Some(parent) = parents.pop() {
            // Windows keeps a parent's pid on its children after the parent exits and the pid is
            // handed on, so a child counts only when it started after its parent.
            let born = self.0.iter().find(|p| p.pid == parent).map(created);
            for child in self.0.iter().filter(|p| {
                p.ppid == parent && p.pid != pid && born.is_none_or(|b| created(p) >= b)
            }) {
                if !found.contains(child) {
                    parents.push(child.pid);
                    found.push(child.clone());
                }
            }
        }
        found
    }

    /// The processes in the session `pid` leads.
    #[must_use]
    pub fn session(&self, pid: i32) -> Vec<Process> {
        self.0
            .iter()
            .filter(|p| pid > 1 && p.sid == pid)
            .cloned()
            .collect()
    }

    /// Whether `process` is still running: its pid is in the table, with the same start.
    #[must_use]
    pub fn alive(&self, process: &Process) -> bool {
        self.0
            .iter()
            .any(|p| p.pid == process.pid && p.started == process.started)
    }
}

/// The pids of the processes whose working folder is `dir` or inside it, where the system says;
/// None where it can't be told.
///
/// Windows keeps a process's working folder only in that process's own memory, so it is not told
/// there.
#[must_use]
pub fn working_in(dir: &std::path::Path) -> Option<Vec<i32>> {
    #[cfg(target_os = "linux")]
    {
        let entries = std::fs::read_dir("/proc").ok()?;
        Some(
            entries
                .flatten()
                .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
                .filter(|pid| {
                    std::fs::read_link(format!("/proc/{pid}/cwd"))
                        .is_ok_and(|cwd| cwd.starts_with(dir))
                })
                .collect(),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        None
    }
}

/// Process `pid` as the table has it now.
#[must_use]
pub fn find(pid: i32) -> Option<Process> {
    read_one(pid)
}

/// Sends `signal` to `process` if it is still the process that was read. Never to init or to
/// Patchwork itself. Whether it was sent.
#[cfg(unix)]
#[expect(
    clippy::must_use_candidate,
    reason = "it is called to send the signal; few callers need to know whether it was sent"
)]
pub fn signal(process: &Process, signal: i32) -> bool {
    if process.pid <= 1 || process.pid == std::process::id() as i32 {
        return false;
    }
    if read_one(process.pid).is_none_or(|now| now.started != process.started) {
        return false;
    }
    let Ok(signal) = nix::sys::signal::Signal::try_from(signal) else {
        return false;
    };
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(process.pid), signal).is_ok()
}

/// Ends `process` if it is still the process that was read. Never Patchwork itself. Whether it
/// was ended.
///
/// Windows has no signals a console program can be sent, so every signal ends it.
#[cfg(windows)]
#[expect(
    clippy::must_use_candidate,
    reason = "it is called to end the process; few callers need to know whether it was ended"
)]
pub fn signal(process: &Process, _signal: i32) -> bool {
    if process.pid <= 0 || process.pid == std::process::id() as i32 {
        return false;
    }
    let (Ok(pid), Ok(created)) = (u32::try_from(process.pid), process.started.parse()) else {
        return false;
    };
    super::win32::terminate(pid, created)
}

/// How long `process` has run on the processor, in 100 ns units, while it is still the process
/// that was read.
#[cfg(windows)]
#[must_use]
pub fn busy_time(process: &Process) -> Option<u64> {
    super::win32::busy(
        u32::try_from(process.pid).ok()?,
        process.started.parse().ok()?,
    )
}

/// Whether process `pid`, which Patchwork started and has not reaped, has exited.
#[cfg(windows)]
#[must_use]
pub fn exited(pid: u32) -> bool {
    super::win32::exited(pid)
}

/// When `process` started, as a number that orders processes by their start where the table
/// gives one: Windows does; elsewhere every process counts as started at once.
fn created(process: &Process) -> u64 {
    if cfg!(windows) {
        process.started.parse().unwrap_or(0)
    } else {
        0
    }
}

#[cfg(target_os = "linux")]
fn read_all() -> Option<Vec<Process>> {
    let entries = std::fs::read_dir("/proc").ok()?;
    Some(
        entries
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
            .filter_map(read_one)
            .collect(),
    )
}

/// Process `pid` from `/proc/<pid>/stat`, whose fields after the program's name, which may hold
/// spaces and parentheses, are its state, parent, group, session, …, and 20th its start time.
#[cfg(target_os = "linux")]
fn read_one(pid: i32) -> Option<Process> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = stat
        .get(stat.rfind(')')? + 1..)?
        .split_whitespace()
        .collect();
    if *fields.first()? == "Z" {
        return None;
    }
    Some(Process {
        pid,
        ppid: fields.get(1)?.parse().ok()?,
        sid: fields.get(3)?.parse().ok()?,
        started: fields.get(19)?.to_string(),
    })
}

/// Elsewhere on Unix, from `ps`, which names no session.
#[cfg(all(unix, not(target_os = "linux")))]
fn read_all() -> Option<Vec<Process>> {
    ps(&["-A"])
}

#[cfg(all(unix, not(target_os = "linux")))]
fn read_one(pid: i32) -> Option<Process> {
    ps(&["-p", &pid.to_string()])?
        .into_iter()
        .find(|p| p.pid == pid)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn ps(which: &[&str]) -> Option<Vec<Process>> {
    let out = crate::platform::host_command("ps")
        .args(which)
        .args(["-o", "pid=,ppid=,stat=,lstart="])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    Some(
        text.lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let pid = parts.next()?.parse().ok()?;
                let parent_pid = parts.next()?.parse().ok()?;
                let state = parts.next()?;
                let started = parts.collect::<Vec<_>>().join(" ");
                (!state.starts_with('Z')).then_some(Process {
                    pid,
                    ppid: parent_pid,
                    sid: 0,
                    started,
                })
            })
            .collect(),
    )
}

/// The processes running now, from the system's snapshot.
#[cfg(windows)]
fn read_all() -> Option<Vec<Process>> {
    Some(
        super::win32::processes(None)?
            .into_iter()
            .filter_map(from_entry)
            .collect(),
    )
}

#[cfg(windows)]
fn read_one(pid: i32) -> Option<Process> {
    super::win32::processes(Some(u32::try_from(pid).ok()?))?
        .into_iter()
        .find_map(from_entry)
}

/// A process from the snapshot, with when it was created, in 100 ns units since 1601, as its
/// start.
#[cfg(windows)]
fn from_entry(entry: super::win32::Entry) -> Option<Process> {
    Some(Process {
        pid: i32::try_from(entry.pid).ok()?,
        ppid: i32::try_from(entry.ppid).ok()?,
        sid: 0,
        started: entry.created.to_string(),
    })
}

/// Sends `signal` to the process group led by `pid`. Agent children are spawned
/// as group leaders, so this also reaches their own subprocesses.
#[cfg(unix)]
pub fn signal_process_group(pid: u32, signal: i32) {
    let (Ok(pid), Ok(signal)) = (
        i32::try_from(pid),
        nix::sys::signal::Signal::try_from(signal),
    ) else {
        return;
    };
    let _ = nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), signal);
}

/// Ends the process and the processes it started, at once: its job when Patchwork started it
/// tied to itself (see [`super::tied`]), else its tree as the table has it now.
///
/// Windows has no signals a console program can be sent, so either one does this. Agents started
/// through a `.cmd` shim run under `cmd.exe`, so killing the shim alone would leave the agent
/// running.
#[cfg(windows)]
pub fn signal_process_group(pid: u32, _signal: i32) {
    if super::tied::end(pid) {
        return;
    }
    let (Ok(pid), Some(table)) = (i32::try_from(pid), Snapshot::read()) else {
        return;
    };
    for process in table.tree(pid) {
        signal(&process, SIGKILL);
    }
}

/// Signals for `signal_process_group`. Windows libc has no SIGKILL, and the call ignores the
/// signal there, so the values only need to exist.
#[cfg(unix)]
pub use libc::{SIGKILL, SIGTERM};
#[cfg(windows)]
pub const SIGKILL: i32 = 9;
#[cfg(windows)]
pub const SIGTERM: i32 = 15;
