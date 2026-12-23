//! Runs each agent in its own systemd scope, under one slice with a memory cap.
//!
//! When an agent's work exhausts memory, systemd then stops that agent alone
//! instead of the app, whose cgroup would otherwise hold every agent's memory.
//! Each build of the app has its own slice inside that one, so it can stop the
//! agents a crashed run of itself left behind without touching another build's.

use crate::platform::Locked;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SLICE: &str = "app-patchwork-agents.slice";

/// The slice `SLICE` sits in, which holds nothing else. The desktop runs each app beside it, this
/// one too, so this is where the agents' share of the processor is weighed against theirs.
const OUTER_SLICE: &str = "app-patchwork.slice";

/// This build's slice inside `SLICE`, named after the AppImage or executable path.
fn build_slice() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let path = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_default();
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        // A dash in a slice name nests it: this one sits inside `SLICE`.
        format!(
            "{}-{:016x}.slice",
            SLICE.trim_end_matches(".slice"),
            hasher.finish()
        )
    })
}

/// `systemd-run` set to start the command that follows in a new scope under this build's
/// slice. The command keeps systemd-run's pid, so signals and waits reach it itself, and its
/// arguments reach it as they are: systemd 254 and later would otherwise expand each `$NAME`
/// in them. A scope stops as a whole when the kernel kills one of its processes for memory,
/// and stopping it sends SIGKILL to whatever is left after `stop_after`.
fn scope_command(run: &SystemdRun, unit: Option<&str>, stop_after: &str) -> Command {
    let mut cmd = crate::platform::command(&run.path);
    cmd.args(["--user", "--scope", "--quiet", "--collect"])
        .args(run.literal.then_some(LITERAL_ARGV))
        .arg(format!("--slice={}", build_slice()))
        .args(unit.map(|u| format!("--unit={u}")))
        .arg("--property=OOMPolicy=stop")
        .arg(format!("--property=TimeoutStopSec={stop_after}"))
        .arg("--");
    cmd
}

/// Keeps systemd-run from expanding `$NAME` in the command it starts. Versions before 254 reject
/// it, and start a scope's command as it is given anyway.
const LITERAL_ARGV: &str = "--expand-environment=no";

/// `systemd-run`, and whether it takes [`LITERAL_ARGV`].
struct SystemdRun {
    path: PathBuf,
    literal: bool,
}

/// Sets up agent scopes ahead of the first turn, stopping the agents and commands that a
/// previous run of this build left running when it crashed or was killed.
pub fn prepare() {
    systemd_run();
}

/// What [`systemd_run`] found, once it has looked.
static RUN: OnceLock<Option<SystemdRun>> = OnceLock::new();

/// `systemd-run`, once it has started a test scope and the slice's limit is set.
/// None without a systemd user manager; agents and commands then start directly.
fn systemd_run() -> Option<&'static SystemdRun> {
    RUN.get_or_init(|| {
        std::env::var_os("XDG_RUNTIME_DIR")?;
        let cwd = std::env::current_dir().unwrap_or_default();
        let path = crate::platform::processes::programs::find_in(
            "systemd-run",
            crate::platform::path_var(),
            &cwd,
        )?;
        // An agent's own process, which runs its hooks, sits in the slice it would stop.
        if !in_agent_scope() {
            systemctl(&["stop", build_slice()]);
        }
        let starts = |literal| {
            let run = SystemdRun {
                path: path.clone(),
                literal,
            };
            let started = scope_command(&run, None, "5s")
                .arg("true")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            started.then_some(run)
        };
        let Some(run) = starts(true).or_else(|| starts(false)) else {
            log::info!("agent scopes are off: systemd-run could not start a scope");
            return None;
        };
        limit_slice();
        weigh_agents(SHARE);
        // Kills from before this run are not this run's agents'.
        if let Some(now) = memory_kills() {
            MEMORY_KILLS.locked().seen = now;
        }
        Some(run)
    })
    .as_ref()
}

/// Whether this process runs in an agent's scope, as Patchwork's own agent does.
fn in_agent_scope() -> bool {
    static INSIDE: OnceLock<bool> = OnceLock::new();
    *INSIDE.get_or_init(|| {
        std::fs::read_to_string("/proc/self/cgroup")
            .is_ok_and(|cgroup| cgroup.contains("/patchwork-agent-"))
    })
}

/// Caps the agents together so they leave about 6 GiB free before they are throttled and
/// 4 GiB before the kernel kills one; small machines still give them half of RAM before
/// throttling and three quarters before a kill. Throttling stalls the whole user session,
/// and systemd-oomd kills an agent once that stall lasts, so it has to start late. Swap
/// stays allowed: files agents leave in a tmpfs /tmp stay charged to the slice after they
/// exit, and without swap that memory could never be reclaimed.
fn limit_slice() {
    const GIB: u64 = 1 << 30;
    let Some(total) = total_memory() else {
        return;
    };
    let high = format!(
        "MemoryHigh={}",
        total.saturating_sub(6 * GIB).max(total / 2)
    );
    let max = format!(
        "MemoryMax={}",
        total.saturating_sub(4 * GIB).max(total / 4 * 3)
    );
    if !systemctl(&[
        "set-property",
        "--runtime",
        SLICE,
        &high,
        &max,
        // Lifts the no-swap limit that earlier builds set on the slice for this boot.
        "MemorySwapMax=infinity",
    ]) {
        log::warn!(slice = SLICE; "could not set the memory limit on {{slice}}");
    }
}

/// The agents' share of a contended processor. They give way to this app and every other one, as
/// when several of them build at once: every app weighs 100 by default. They still get all that is
/// left idle, so nothing they do alone takes longer.
const SHARE: &str = "CPUWeight=20";

/// Agents run only where nothing else wants the processor, and the kernel puts them off it at once
/// when something does. With a mere smaller share they keep a core until their time on it is up,
/// which the window's frames then wait for.
const LEFTOVERS: &str = "CPUWeight=idle";

/// Sets the agents' share of the processor to `share`, and has them give way at the disk.
fn weigh_agents(share: &str) {
    if !systemctl(&[
        "set-property",
        "--runtime",
        OUTER_SLICE,
        share,
        "IOWeight=20",
    ]) {
        log::warn!(slice = OUTER_SLICE, share; "could not set {{share}} on {{slice}}");
    }
}

/// How long after the last key, click, scroll or resize the window still comes first.
const USED_FOR: Duration = Duration::from_secs(2);

/// When the window was last used, while a thread of [`window_used`] is around to see it end.
static USED: Mutex<Option<Instant>> = Mutex::new(None);

/// Puts the window ahead of the agents while it is used, so its frames wait for none of them.
///
/// Call it on every key, click, scroll and resize; it returns at once. Agents get only what is left
/// of a contended processor until [`USED_FOR`] after the last call, then their share again. It is
/// not kept up for longer because another app that fills the processor would leave them none.
pub fn window_used() {
    // Without the slice, or running inside it as an agent's own command does, there is nobody to
    // put behind this app.
    if !RUN.get().is_some_and(Option::is_some) || in_agent_scope() {
        return;
    }
    if USED.locked().replace(Instant::now()).is_none() {
        std::thread::spawn(put_window_first);
    }
}

/// Keeps the agents behind until the window is no longer used.
fn put_window_first() {
    // One at a time, so the share a thread gives back is not taken for the next one's.
    static CHANGING: Mutex<()> = Mutex::new(());
    let _changing = CHANGING.locked();
    let mut behind = false;
    loop {
        if !behind && processor_contended() {
            weigh_agents(LEFTOVERS);
            behind = true;
        }
        let left = {
            let mut used = USED.locked();
            let left = used.and_then(|at| USED_FOR.checked_sub(at.elapsed()));
            if left.is_none() {
                *used = None;
            }
            left
        };
        let Some(left) = left else { break };
        std::thread::sleep(left);
    }
    if behind {
        weigh_agents(SHARE);
    }
}

/// Whether anything has been waiting for the processor lately. True where the kernel does not say.
fn processor_contended() -> bool {
    const WAITING_PERCENT: f32 = 2.;
    let Ok(pressure) = std::fs::read_to_string("/proc/pressure/cpu") else {
        return true;
    };
    pressure
        .split_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))
        .and_then(|percent| percent.parse::<f32>().ok())
        .is_none_or(|percent| percent >= WAITING_PERCENT)
}

/// Stops the agent's scope with whatever is still running in it.
///
/// That includes commands the agent started in sessions of their own, which its process group
/// does not reach. Returns whether the stop was queued: false when the scope has ended, or is not set up yet.
#[expect(
    clippy::must_use_candidate,
    reason = "it is called to stop the scope; few callers need to know whether it was queued"
)]
pub fn stop(unit: &str) -> bool {
    systemctl(&["stop", "--no-block", unit])
}

/// Whether anything still runs in the scope `unit`.
#[cfg(unix)]
#[must_use]
pub fn active(unit: &str) -> bool {
    systemctl(&["is-active", "--quiet", unit])
}

/// Runs `systemctl --user` with `args`; whether it succeeded.
fn systemctl(args: &[&str]) -> bool {
    crate::platform::host_command("systemctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// How many processes the kernel has killed for memory in this build's slice, as the slice's
/// cgroup counts them, with the kills in every scope under it: this build's agents and the
/// commands it ran for them. None where there is no such count: without systemd, off Linux, or
/// before the slice has held anything.
fn memory_kills() -> Option<u64> {
    // Found once it can be: a lookup that fails is tried again the next time.
    static EVENTS: OnceLock<PathBuf> = OnceLock::new();
    let events = if let Some(events) = EVENTS.get() {
        events
    } else {
        let shown = crate::platform::host_command("systemctl")
            .args([
                "--user",
                "show",
                "--property=ControlGroup",
                "--value",
                build_slice(),
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let group = String::from_utf8(shown.stdout).ok()?;
        let group = group.trim().trim_start_matches('/');
        if group.is_empty() {
            return None;
        }
        EVENTS.get_or_init(|| {
            PathBuf::from("/sys/fs/cgroup")
                .join(group)
                .join("memory.events")
        })
    };
    let text = std::fs::read_to_string(events).ok()?;
    let line = text.lines().find(|l| l.starts_with("oom_kill "))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// How long a memory kill that no agent's exit has answered for stays one to answer for. An
/// agent's exit follows the kill of one of its processes within moments; a kill among the
/// commands Patchwork runs itself is no agent's, and must not be blamed on one that is killed
/// for another reason later.
const KILL_STANDS_FOR: Duration = Duration::from_secs(30);

/// The kernel's memory kills in the slice: the count last read, how many of those no agent's
/// exit has answered for yet, and when the newest of them was seen.
struct MemoryKills {
    seen: u64,
    unanswered: u64,
    at: Option<Instant>,
}

static MEMORY_KILLS: Mutex<MemoryKills> = Mutex::new(MemoryKills {
    seen: 0,
    unanswered: 0,
    at: None,
});

/// Reads the count and notes the kills since the last read. A count below the last one is a
/// slice made anew, which counts from nothing again.
fn note_memory_kills(kills: &mut MemoryKills) {
    let Some(now) = memory_kills() else {
        return;
    };
    let new = if now >= kills.seen {
        now - kills.seen
    } else {
        now
    };
    kills.seen = now;
    if new > 0 {
        kills.unanswered += new;
        kills.at = Some(Instant::now());
    }
}

/// Whether the kernel has just killed a process of an agent for memory.
///
/// Asked as an agent ends on a signal: other things send the same signal, and it ran out of
/// memory only when this says so. Each kill answers for one agent, so two agents killed at once are both told.
pub fn killed_for_memory() -> bool {
    let mut kills = MEMORY_KILLS.locked();
    note_memory_kills(&mut kills);
    if kills.at.is_none_or(|at| at.elapsed() > KILL_STANDS_FOR) {
        kills.unanswered = 0;
    }
    let answered = kills.unanswered > 0;
    kills.unanswered = kills.unanswered.saturating_sub(1);
    answered
}

/// Total RAM in bytes, from /proc/meminfo.
fn total_memory() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

/// `cmd` run in a new scope under the agents' slice, with the scope's unit name, or `cmd`
/// itself when scopes are unavailable. Arguments added afterwards still go to the agent.
#[must_use]
pub fn scoped(cmd: Command) -> (Command, Option<String>) {
    in_scope(cmd, "agent", "5s")
}

/// `cmd` run in a new scope of its own, as [`scoped`] runs an agent, for a command an agent, a
/// hook or a check runs. Stopping it sends SIGKILL to whatever is left after 3 seconds.
#[must_use]
pub fn command_scope(cmd: Command) -> (Command, Option<String>) {
    in_scope(cmd, "command", "3s")
}

#[cfg_attr(
    target_os = "linux",
    expect(
        clippy::needless_pass_by_value,
        reason = "elsewhere `cmd` itself is returned"
    )
)]
fn in_scope(cmd: Command, kind: &str, stop_after: &str) -> (Command, Option<String>) {
    #[cfg(target_os = "linux")]
    let cmd = raise_oom_score(&cmd);
    let (out, unit) = match systemd_run() {
        None => (cmd, None),
        Some(run) => {
            let unit = format!("patchwork-{kind}-{}.scope", uuid::Uuid::new_v4().simple());
            let mut scoped = scope_command(run, Some(&unit), stop_after);
            scoped.arg(cmd.get_program()).args(cmd.get_args());
            carry_setup(&cmd, &mut scoped);
            (scoped, Some(unit))
        }
    };
    #[cfg(target_os = "linux")]
    let out = without_huge_pages(out);
    (out, unit)
}

/// `cmd` set to use, with everything it starts, plain pages instead of transparent huge pages.
///
/// A build an agent runs asks for huge pages by the gigabyte, and the kernel frees whole
/// contiguous blocks for them by reclaiming memory, even with plenty free. Among what it reclaims
/// are this app's own pages, which its window then reads back from swap and disk while it draws,
/// stalling frames for up to seconds. Builds run about as fast without them.
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "a child's setup before exec has only an unsafe interface"
)]
fn without_huge_pages(mut cmd: Command) -> Command {
    use std::os::unix::process::CommandExt as _;
    // SAFETY: the closure runs in the child between fork and exec, where it makes one system
    // call, which is async-signal-safe, and touches no memory shared with the parent.
    unsafe {
        cmd.pre_exec(|| {
            // The flag is kept across exec and fork. A kernel without it still runs the agent.
            let _ = libc::prctl(libc::PR_SET_THP_DISABLE, 1, 0, 0, 0);
            Ok(())
        })
    };
    cmd
}

fn carry_setup(from: &Command, to: &mut Command) {
    for (key, value) in from.get_envs() {
        match value {
            Some(value) => to.env(key, value),
            None => to.env_remove(key),
        };
    }
    if let Some(dir) = from.get_current_dir() {
        to.current_dir(dir);
    }
}

/// Makes the kernel kill agents before the app or the desktop when memory runs out.
/// Everything the agent starts inherits the score.
#[cfg(target_os = "linux")]
fn raise_oom_score(cmd: &Command) -> Command {
    let mut raised = crate::platform::command("/bin/sh");
    raised
        .arg("-c")
        .arg("{ echo 800 >/proc/self/oom_score_adj; } 2>/dev/null; exec \"$0\" \"$@\"")
        .arg(cmd.get_program())
        .args(cmd.get_args());
    carry_setup(cmd, &mut raised);
    raised
}
