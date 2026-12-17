//! The Windows process table and the calls that act on one process, which Windows only offers
//! through its C API.
//!
//! A process is told apart from a later one given the same pid by when it was created, which
//! is checked on the handle the call then acts through, so a pid handed on is never hit.

#![expect(
    unsafe_code,
    reason = "the process table, process times and threads are reached through the Win32 API"
)]

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::TerminateJobObject;
use windows::Win32::System::Threading::{
    GetExitCodeProcess, GetProcessTimes, OpenProcess, OpenThread, PROCESS_ACCESS_RIGHTS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, ResumeThread, THREAD_SUSPEND_RESUME,
    TerminateProcess,
};

/// The exit code Windows reports for a process that has not exited.
const STILL_ACTIVE: u32 = 259;

/// The exit code a process ended by Patchwork gets, as `taskkill /F` gives.
const KILLED: u32 = 1;

/// One process in the table: its pid, its parent's, and when it was created, in 100 ns units
/// since 1601.
#[derive(Debug, Clone, Copy)]
pub(super) struct Entry {
    pub(super) pid: u32,
    pub(super) ppid: u32,
    pub(super) created: u64,
}

/// A handle that is closed when dropped.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by this module and is closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The processes running now, `only` the one with that pid when given. A process Patchwork
/// can't open, such as one of the system's or another user's, is left out: without its creation
/// time it can't be told apart from a later one with its pid.
pub(super) fn processes(only: Option<u32>) -> Option<Vec<Entry>> {
    // SAFETY: plain call; the handle it returns is owned below.
    let snapshot = Owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?);
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..PROCESSENTRY32W::default()
    };
    let mut found = Vec::new();
    // SAFETY: `entry` is a PROCESSENTRY32W with its size set, as the call requires.
    let mut more = unsafe { Process32FirstW(snapshot.0, &raw mut entry) }.is_ok();
    while more {
        let pid = entry.th32ProcessID;
        if only.is_none_or(|only| only == pid)
            && let Some(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)
            && running(&process)
            && let Some(created) = times(&process).map(|t| t.created)
        {
            found.push(Entry {
                pid,
                ppid: entry.th32ParentProcessID,
                created,
            });
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.0, &raw mut entry) }.is_ok();
    }
    Some(found)
}

/// When a process was created and how long it has run on the processor, in 100 ns units.
struct Times {
    created: u64,
    busy: u64,
}

fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<Owned> {
    // SAFETY: plain call; the handle it returns is owned.
    unsafe { OpenProcess(access, false, pid) }.ok().map(Owned)
}

fn times(process: &Owned) -> Option<Times> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: the handle is open with query access, and each pointer is to a FILETIME.
    unsafe {
        GetProcessTimes(
            process.0,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    }
    .ok()?;
    let value = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(Times {
        created: value(created),
        busy: value(kernel) + value(user),
    })
}

/// Whether the process has not exited. One that has stays in the system while a handle to it is
/// open, as Patchwork holds one to each program it started until it reaps it.
fn running(process: &Owned) -> bool {
    let mut code = 0;
    // SAFETY: the handle is open with query access, and `code` is a u32.
    unsafe { GetExitCodeProcess(process.0, &raw mut code) }.is_ok() && code == STILL_ACTIVE
}

/// Process `pid` if it is still running and is the one created at `created`.
fn same(pid: u32, created: u64, access: PROCESS_ACCESS_RIGHTS) -> Option<Owned> {
    let process = open(pid, access | PROCESS_QUERY_LIMITED_INFORMATION)?;
    (running(&process) && times(&process)?.created == created).then_some(process)
}

/// Ends process `pid` if it is still the one created at `created`. Whether it was ended.
pub(super) fn terminate(pid: u32, created: u64) -> bool {
    same(pid, created, PROCESS_TERMINATE).is_some_and(|process| {
        // SAFETY: the handle is open with terminate access.
        unsafe { TerminateProcess(process.0, KILLED) }.is_ok()
    })
}

/// How long process `pid` has run on the processor, in 100 ns units, while it is still the one
/// created at `created`.
pub(super) fn busy(pid: u32, created: u64) -> Option<u64> {
    times(&same(pid, created, PROCESS_QUERY_LIMITED_INFORMATION)?).map(|t| t.busy)
}

/// Whether process `pid` has exited and its handle is still held, so it waits to be reaped.
pub(super) fn exited(pid: u32) -> bool {
    open(pid, PROCESS_QUERY_LIMITED_INFORMATION).is_some_and(|process| !running(&process))
}

/// Resumes the threads of process `pid`, which was started suspended. Whether any was resumed.
pub(super) fn resume(pid: u32) -> bool {
    // SAFETY: plain call; the handle it returns is owned below.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return false;
    };
    let snapshot = Owned(snapshot);
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..THREADENTRY32::default()
    };
    let mut resumed = false;
    // SAFETY: `entry` is a THREADENTRY32 with its size set, as the call requires.
    let mut more = unsafe { Thread32First(snapshot.0, &raw mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: plain call; the handle it returns is owned.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID) };
            if let Ok(thread) = thread.map(Owned) {
                // SAFETY: the handle is open with suspend and resume access.
                resumed |= unsafe { ResumeThread(thread.0) } != u32::MAX;
            }
        }
        // SAFETY: as above.
        more = unsafe { Thread32Next(snapshot.0, &raw mut entry) }.is_ok();
    }
    resumed
}

/// Ends every process in the job whose handle is `job`.
pub(super) fn terminate_job(job: isize) -> bool {
    // SAFETY: the caller holds the job's handle open for the length of the call.
    unsafe { TerminateJobObject(HANDLE(job as *mut core::ffi::c_void), KILLED) }.is_ok()
}
