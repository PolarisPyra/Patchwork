//! Programs tied to Patchwork, so none outlives it.
//!
//! On Windows a program keeps running when the program that started it ends, and so does
//! everything it started. Each program started here runs in a job object of its own, which takes
//! in everything it starts. Stopping it ends the job, the whole tree at once; and when Patchwork
//! ends, however it ends, Windows closes Patchwork's handle to each job, which ends what is in it.
//!
//! Elsewhere programs stop with their process group, or the systemd scope they run in (see
//! [`super::contained`] and [`super::scope`]), and a program started here starts as it always has.

use std::io;
use std::process::{Child, Command};

/// Starts `cmd` tied to Patchwork. On Windows it starts with no console window, as
/// [`super::programs::hide_console`] gives, and suspended, so that nothing it starts can run
/// before it is in its job.
///
/// # Errors
///
/// Returns the error starting it gave, or one when it could not be let run once tied.
pub fn spawn(cmd: &mut Command) -> io::Result<Child> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        const CREATE_SUSPENDED: u32 = 0x0000_0004;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = cmd.spawn()?;
        tie(child.id(), child.as_raw_handle());
        if !super::win32::resume(child.id()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other(format!(
                "{} could not be started",
                cmd.get_program().to_string_lossy()
            )));
        }
        Ok(child)
    }
    #[cfg(not(windows))]
    cmd.spawn()
}

#[cfg(windows)]
pub use job::{Job, active, end, tie};

#[cfg(windows)]
mod job {
    use std::os::windows::io::RawHandle;
    use std::sync::{Arc, Mutex};

    use win32job::ExtendedLimitInfo;

    use crate::platform::Locked;

    /// The jobs of the programs started here, by pid, newest last. A job stays until nothing in
    /// it runs, so what a program left running when it exited is still ended with it.
    static JOBS: Mutex<Vec<(u32, Arc<Job>)>> = Mutex::new(Vec::new());

    /// A job object that ends what is in it when Patchwork closes it or exits.
    ///
    /// A program in it may still break away from it, as one asks to only when it means to
    /// outlive the program that started it; it would otherwise fail to start.
    #[derive(Debug)]
    pub struct Job(Mutex<Option<win32job::Job>>);

    impl Job {
        #[must_use]
        pub fn new() -> Option<Job> {
            let mut limits = ExtendedLimitInfo::new();
            limits.limit_kill_on_job_close().limit_breakaway_ok();
            let job = win32job::Job::create_with_limit_info(&limits).ok()?;
            Some(Job(Mutex::new(Some(job))))
        }

        /// Puts the process whose handle is `process` in the job. Whether it went in.
        pub fn assign(&self, process: RawHandle) -> bool {
            self.0
                .locked()
                .as_ref()
                .is_some_and(|job| job.assign_process(process as isize).is_ok())
        }

        /// Puts this process in the job, so everything it starts after is in the job too, and
        /// ends with it once the job's last handle, this process's own, closes.
        #[must_use]
        pub fn assign_self(&self) -> bool {
            self.0
                .locked()
                .as_ref()
                .is_some_and(|job| job.assign_current_process().is_ok())
        }

        /// Ends everything in the job now.
        pub fn terminate(&self) {
            if let Some(job) = self.0.locked().as_ref() {
                super::super::win32::terminate_job(job.handle());
            }
        }

        /// Whether anything in the job still runs.
        pub fn active(&self) -> bool {
            self.0
                .locked()
                .as_ref()
                .and_then(|job| job.query_basic_and_io_accounting_info().ok())
                .is_some_and(|info| info.active_processes > 0)
        }

        /// Whether process `pid` is in the job.
        fn holds(&self, pid: u32) -> bool {
            self.0
                .locked()
                .as_ref()
                .and_then(|job| job.query_process_id_list().ok())
                .is_some_and(|pids| pids.contains(&(pid as usize)))
        }
    }

    /// Ties the running process `pid`, whose handle is `process`, to Patchwork, for one started
    /// some other way than [`super::spawn`], such as a shell in a pseudo-terminal. What it
    /// starts after this is tied too.
    pub fn tie(pid: u32, process: RawHandle) {
        let Some(job) = Job::new() else {
            log::warn!(pid; "could not make a job for process {{pid}}; it may outlive Patchwork");
            return;
        };
        if !job.assign(process) {
            log::warn!(pid; "could not put process {{pid}} in a job; it may outlive Patchwork");
            return;
        }
        let mut jobs = JOBS.locked();
        jobs.retain(|(_, job)| job.active());
        jobs.push((pid, Arc::new(job)));
    }

    /// Ends the program `pid` started here and everything in its job.
    ///
    /// Whether that ended all `pid` names: false when no job of a program `pid` started here still
    /// runs, or when the pid has since been handed to a program outside it.
    pub fn end(pid: u32) -> bool {
        let job = {
            let mut jobs = JOBS.locked();
            jobs.retain(|(_, job)| job.active());
            jobs.iter()
                .rev()
                .find(|(tied, _)| *tied == pid)
                .map(|(_, job)| Arc::clone(job))
        };
        let Some(job) = job else {
            return false;
        };
        let held = job.holds(pid);
        job.terminate();
        held || i32::try_from(pid).is_ok_and(|pid| super::super::running::find(pid).is_none())
    }

    /// Whether anything still runs in the job of the program `pid` started here; None when it
    /// was not started here.
    pub fn active(pid: u32) -> Option<bool> {
        JOBS.locked()
            .iter()
            .rev()
            .find(|(tied, _)| *tied == pid)
            .map(|(_, job)| job.active())
    }
}
