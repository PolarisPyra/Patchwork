//! A command run in a range of its own, which stopping it ends whole.
//!
//! The range is a process group of its own, and on Linux a systemd scope of its own too, which
//! still holds what it starts in sessions of its own; on Windows, a job object. Stopping it sends SIGTERM to all of it, then SIGKILL to what is left after
//! [`STOP_GRACE`]. Windows has no SIGTERM, so the job ends at once there.

use std::io;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

/// How long a stopped command has to end before what is left of it is killed.
pub const STOP_GRACE: Duration = Duration::from_secs(3);

/// Starts `cmd` in a range of its own, with `stdin` and its output piped. The scope is a new
/// command that takes none of `cmd`'s pipes, which is why they are given here.
///
/// # Errors
///
/// Returns an error when the command cannot be started.
pub fn spawn(cmd: Command, stdin: Stdio) -> io::Result<(Child, Range)> {
    let (mut cmd, unit) = super::scope::command_scope(cmd);
    cmd.stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW)
    };
    let child = cmd.spawn()?;
    #[cfg(windows)]
    let job = {
        let job = windows::Job::new();
        if let Some(job) = &job {
            job.assign(&child);
        }
        job.map(std::sync::Arc::new)
    };
    #[cfg(windows)]
    let _ = unit;
    let range = Range {
        pid: child.id(),
        #[cfg(unix)]
        unit,
        #[cfg(windows)]
        job,
    };
    Ok((child, range))
}

/// What one command and everything it started run in.
#[derive(Debug, Clone)]
pub struct Range {
    pid: u32,
    #[cfg(unix)]
    unit: Option<String>,
    #[cfg(windows)]
    job: Option<std::sync::Arc<windows::Job>>,
}

impl Range {
    /// Stops the command and everything it started, and returns at once: SIGTERM now, and
    /// SIGKILL to what is left after [`STOP_GRACE`].
    pub fn stop(&self) {
        #[cfg(unix)]
        {
            use super::running::{SIGKILL, SIGTERM, signal_process_group};
            // The scope's own stop signals all of it, then kills what is left after the grace.
            // A scope not yet set up, or none, leaves it to the group.
            let scoped = self.unit.as_deref().is_some_and(super::scope::stop);
            if !scoped {
                signal_process_group(self.pid, SIGTERM);
            }
            let pid = self.pid;
            std::thread::spawn(move || {
                let deadline = Instant::now() + STOP_GRACE;
                while group_alive(pid) && Instant::now() < deadline {
                    // How often the group is checked while it is given time to exit.
                    std::thread::sleep(Duration::from_millis(20));
                }
                signal_process_group(pid, SIGKILL);
            });
        }
        #[cfg(windows)]
        match &self.job {
            Some(job) => job.terminate(),
            None => super::running::signal_process_group(self.pid, super::running::SIGKILL),
        }
    }

    /// Whether anything the command started still runs, with the command itself or after it.
    #[must_use]
    pub fn running(&self) -> bool {
        #[cfg(unix)]
        {
            group_alive(self.pid) || self.unit.as_deref().is_some_and(super::scope::active)
        }
        #[cfg(windows)]
        {
            self.job.as_ref().is_some_and(|job| job.active())
        }
    }
}

/// Whether any process is left in the process group `pid` leads.
#[cfg(unix)]
fn group_alive(pid: u32) -> bool {
    i32::try_from(pid)
        .is_ok_and(|pid| nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), None).is_ok())
}

#[cfg(windows)]
pub mod windows {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::Mutex;

    use win32job::ExtendedLimitInfo;

    use crate::platform::Locked;

    /// A job object that ends what is in it when Patchwork closes it or exits.
    #[derive(Debug)]
    pub struct Job(Mutex<Option<win32job::Job>>);

    impl Job {
        #[must_use]
        pub fn new() -> Option<Job> {
            let mut limits = ExtendedLimitInfo::new();
            limits.limit_kill_on_job_close();
            let job = win32job::Job::create_with_limit_info(&limits).ok()?;
            Some(Job(Mutex::new(Some(job))))
        }

        pub fn assign(&self, child: &Child) {
            if let Some(job) = self.0.locked().as_ref() {
                let _ = job.assign_process(child.as_raw_handle() as isize);
            }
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

        pub fn terminate(&self) {
            drop(self.0.locked().take());
        }

        pub fn active(&self) -> bool {
            self.0
                .locked()
                .as_ref()
                .and_then(|job| job.query_basic_and_io_accounting_info().ok())
                .is_some_and(|info| info.active_processes > 0)
        }
    }
}
