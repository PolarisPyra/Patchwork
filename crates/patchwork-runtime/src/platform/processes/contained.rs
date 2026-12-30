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
    let child = super::tied::spawn(&mut cmd)?;
    #[cfg(windows)]
    let _ = unit;
    let range = Range {
        pid: child.id(),
        #[cfg(unix)]
        unit,
    };
    Ok((child, range))
}

/// What one command and everything it started run in.
#[derive(Debug, Clone)]
pub struct Range {
    pid: u32,
    #[cfg(unix)]
    unit: Option<String>,
}

impl Range {
    /// Stops the command and everything it started, and returns at once: SIGTERM now, and
    /// SIGKILL to what is left after [`STOP_GRACE`].
    pub fn stop(&self) {
        self.stop_with_grace(STOP_GRACE);
    }

    /// Stops the command and everything it started, and returns at once: SIGTERM now, and
    /// SIGKILL to what is left after `grace`.
    pub fn stop_with_grace(&self, grace: Duration) {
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
                let deadline = Instant::now() + grace;
                while group_alive(pid) && Instant::now() < deadline {
                    // How often the group is checked while it is given time to exit.
                    std::thread::sleep(Duration::from_millis(20));
                }
                if group_alive(pid) {
                    signal_process_group(pid, SIGKILL);
                }
            });
        }
        #[cfg(windows)]
        {
            let _ = grace;
            super::running::signal_process_group(self.pid, super::running::SIGKILL);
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
            super::tied::active(self.pid).unwrap_or(false)
        }
    }
}

/// Whether any process is left in the process group `pid` leads.
#[cfg(unix)]
fn group_alive(pid: u32) -> bool {
    i32::try_from(pid)
        .is_ok_and(|pid| nix::sys::signal::killpg(nix::unistd::Pid::from_raw(pid), None).is_ok())
}
