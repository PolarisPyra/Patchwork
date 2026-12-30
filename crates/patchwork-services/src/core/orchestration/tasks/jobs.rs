//! The commands Patchwork's own agent runs. Patchwork runs them rather than the agent's process,
//! each in a range of its own, so a command still running at its time limit is not stopped: it
//! moves to the background as a job, listed under its message, which the model reads with
//! `job_output` and stops with `job_kill`, and the user stops from the list. What a command
//! leaves running after it exits is held too, and every job is stopped when the app quits.

use crate::core::system::Locked;
use crate::core::Error;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::core::Core;
use crate::core::harness::tools::{BASH_TIMEOUT, MAX_BASH_TIMEOUT, bash_command, outcome, shell_file};
use crate::core::events::ChatEvent;
use crate::core::orchestration::output::stream::publish;
use crate::core::system::processes::contained::{self, Range, STOP_GRACE};
use crate::core::system::now_ms;
use crate::core::chats::{BackgroundTask, TaskStatus};

/// The tools of Patchwork's own agent that run here.
pub(in crate::core::orchestration) const TOOLS: [&str; 4] =
    ["bash", "job_output", "job_kill", "job_list"];

/// Output a job keeps, its latest.
const KEEP: usize = 1_000_000;

/// Ended jobs a chat keeps for `job_output`, its newest; older ones the model never read are
/// dropped as new ones start.
const KEPT_ENDED: usize = 8;

/// How long a command that has exited gets for what it left running to let go of its output.
const PIPE_GRACE: Duration = Duration::from_secs(1);

/// How long `job_output` waits for a job to end, by default and at most.
const WAIT_MS: u64 = 30_000;
const MAX_WAIT_MS: u64 = 600_000;

/// What cargo prints while another build holds the lock on the build folder it needs.
const BUILD_LOCK: &str = "Blocking waiting for file lock";

/// Every command Patchwork's own agent has started that is still held.
#[derive(Default)]
pub struct Jobs {
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    next: AtomicU64,
}

/// The call a tool runs for.
pub(in crate::core::orchestration) struct Origin {
    pub(in crate::core::orchestration) chat_id: String,
    /// The message the call is shown in, where a job it starts is listed.
    pub(in crate::core::orchestration) message_id: String,
    pub(in crate::core::orchestration) tool_id: String,
    pub(in crate::core::orchestration) root: String,
}

struct Job {
    id: String,
    chat_id: String,
    tool_id: String,
    command: String,
    started_at: u64,
    range: Range,
    state: Mutex<State>,
    /// Signalled on new output, a pipe closing, and the command's exit.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    output: Vec<u8>,
    /// Bytes cut from the start of `output` to keep it to [`KEEP`].
    cut: usize,
    /// How far into the output the model has read, counted from its start.
    read: usize,
    /// Output pipes still open.
    open: u8,
    /// The command's exit code once it has exited: None inside when a signal ended it.
    #[expect(
        clippy::option_option,
        reason = "None until it exits, then its code, which a signal leaves out"
    )]
    exit: Option<Option<i32>>,
    /// The message the job is listed under, once it is in the background.
    listed: Option<String>,
    /// Stopped by the model, the user, or quitting.
    stopped: bool,
    /// Its end has been published.
    ended: bool,
    /// Cargo said it is waiting for another build's lock on the build folder, which a task
    /// worktree shares with the others, and has printed nothing since.
    blocked: bool,
}

impl State {
    fn push(&mut self, bytes: &[u8]) {
        self.output.extend_from_slice(bytes);
        // Cut only once it is twice the limit, so the copy happens rarely.
        if self.output.len() > KEEP * 2 {
            let cut = self.output.len() - KEEP;
            self.output.drain(..cut);
            self.cut += cut;
        }
    }

    /// The output the model has not read yet, which it has read once this returns. A character
    /// still arriving is left for the next read.
    fn take_new(&mut self) -> String {
        let start = self.read.saturating_sub(self.cut);
        let bytes = &self.output[start..];
        let end = match std::str::from_utf8(bytes) {
            Err(e) if e.error_len().is_none() && self.exit.is_none() => e.valid_up_to(),
            _ => bytes.len(),
        };
        let mut text = String::new();
        if self.read < self.cut {
            text = format!("[{} earlier bytes were dropped]\n", self.cut - self.read);
        }
        text.push_str(&String::from_utf8_lossy(&bytes[..end]));
        self.read = self.cut + start + end;
        text
    }
}

impl Job {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.locked()
    }

    /// Copies a pipe into the job's output on its own thread.
    fn read(self: &Arc<Self>, core: Arc<Core>, mut pipe: impl Read + Send + 'static) {
        let job = Arc::clone(self);
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(n) = pipe.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                let mut state = job.lock();
                state.push(&chunk[..n]);
                job.note_blocked(&core, &mut state, &chunk[..n]);
                drop(state);
                job.changed.notify_all();
            }
            job.lock().open -= 1;
            job.changed.notify_all();
        });
    }

    /// Waits for the command on its own thread, and publishes the end of a listed job.
    fn watch(self: &Arc<Self>, core: Arc<Core>, mut child: Child) {
        let job = Arc::clone(self);
        std::thread::spawn(move || {
            let exit = child.wait().ok().and_then(|s| s.code());
            let mut state = job.lock();
            state.exit = Some(exit);
            job.changed.notify_all();
            job.end(&core, &mut state);
        });
    }

    /// Lists the job under `message_id`, as a background task that is running, or has just
    /// ended. Published under the lock, so its end is never published before it.
    fn list(&self, core: &Core, message_id: &str) {
        let mut state = self.lock();
        state.listed = Some(message_id.into());
        let task = self.task(TaskStatus::Running, &state);
        publish(
            core,
            &self.chat_id,
            ChatEvent::BackgroundTaskStarted {
                message_id: message_id.into(),
                task,
            },
        );
        if state.exit.is_some() {
            self.end(core, &mut state);
        }
    }

    /// Notes whether `chunk` shows cargo waiting for another build's lock, and tells a listed job's
    /// background task when that changes, so it shows what the command is waiting on.
    fn note_blocked(&self, core: &Core, state: &mut State, chunk: &[u8]) {
        let text = String::from_utf8_lossy(chunk);
        let blocked = if text.contains(BUILD_LOCK) {
            true
        } else if text.trim().is_empty() {
            state.blocked
        } else {
            false
        };
        if blocked == state.blocked {
            return;
        }
        state.blocked = blocked;
        let Some(message_id) = state.listed.clone().filter(|_| !state.ended) else {
            return;
        };
        let task = self.task(TaskStatus::Running, state);
        publish(
            core,
            &self.chat_id,
            ChatEvent::BackgroundTaskUpdated { message_id, task },
        );
    }

    /// Publishes the end of a listed job, once.
    fn end(&self, core: &Core, state: &mut State) {
        let Some(message_id) = state.listed.clone().filter(|_| !state.ended) else {
            return;
        };
        state.ended = true;
        let status = match state.exit {
            _ if state.stopped => TaskStatus::Stopped,
            Some(Some(0)) => TaskStatus::Done,
            _ => TaskStatus::Failed,
        };
        let task = self.task(status, state);
        publish(
            core,
            &self.chat_id,
            ChatEvent::BackgroundTaskEnded { message_id, task },
        );
    }

    fn task(&self, status: TaskStatus, state: &State) -> BackgroundTask {
        BackgroundTask {
            tool_id: self.tool_id.clone(),
            task_id: Some(self.id.clone()),
            run_id: None,
            kind: "command".into(),
            description: self.command.clone(),
            status,
            started_at: self.started_at,
            summary: (state.blocked && status.is_live())
                .then(|| "Waiting for another build to finish".to_owned()),
            output: None,
            cut_off: false,
        }
    }

    /// Stops the command and all it started. False when it had already exited.
    fn stop(&self) -> bool {
        self.stop_with_grace(STOP_GRACE)
    }

    /// Stops the command and all it started, giving it `grace` before SIGKILL. False when it had
    /// already exited.
    fn stop_with_grace(&self, grace: Duration) -> bool {
        let mut state = self.lock();
        if state.exit.is_some() {
            return false;
        }
        state.stopped = true;
        drop(state);
        self.range.stop_with_grace(grace);
        true
    }

    /// The output the model has not read, and where the job stands.
    fn report(&self) -> String {
        let mut state = self.lock();
        let text = state.take_new();
        let id = &self.id;
        let status = match state.exit {
            None if state.stopped => format!("[job {id} is stopping]"),
            None => format!("[job {id} is still running]"),
            Some(_) if state.stopped => format!("[job {id} was stopped]"),
            Some(Some(code)) => format!("[job {id} exited with code {code}]"),
            Some(None) => format!("[job {id} was ended by a signal]"),
        };
        let text = text.trim_end();
        if text.is_empty() {
            status
        } else {
            format!("{text}\n\n{status}")
        }
    }
}

impl crate::core::orchestration::Runner {
    /// Stops the chat's commands still running, in the background or not, with what each
    /// started. Their ends publish as stopped. A command the turn starts after this sees the
    /// turn stopped and stops itself.
    pub(in crate::core::orchestration) fn stop_jobs(&self, chat_id: &str) {
        let jobs: Vec<Arc<Job>> = self
            .jobs
            .lock()
            .values()
            .filter(|job| job.chat_id == chat_id)
            .cloned()
            .collect();
        // Off the caller's thread, which can be the UI's: a stop asks systemd.
        std::thread::spawn(move || {
            for job in jobs {
                if !job.stop() && job.range.running() {
                    job.range.stop();
                }
            }
        });
    }

    /// Drops the output kept for the chat's ended jobs, and its shell, as the chat is deleted.
    pub(crate) fn forget_jobs(&self, chat_id: &str) {
        self.jobs.forget(chat_id);
        if let Err(e) = std::fs::remove_file(shell_file(chat_id))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            log::warn!("Could not remove the chat's shell file: {e}");
        }
    }
}

impl Jobs {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<Job>>> {
        self.jobs.locked()
    }

    /// The chat's job `id`.
    fn get(&self, chat_id: &str, id: &str) -> Option<Arc<Job>> {
        self.lock()
            .get(id)
            .filter(|job| job.chat_id == chat_id)
            .cloned()
    }

    /// Stops every job and what each left running, waiting past the quit grace so SIGKILL runs
    /// before the app exits. A listed job still running is published as stopped.
    pub(in crate::core::orchestration) fn stop_all(&self, core: &Core) {
        const QUIT_STOP_GRACE: Duration = Duration::from_millis(1500);
        let jobs: Vec<Arc<Job>> = self.lock().values().cloned().collect();
        for job in &jobs {
            if !job.stop_with_grace(QUIT_STOP_GRACE) && job.range.running() {
                job.range.stop_with_grace(QUIT_STOP_GRACE);
            }
        }
        // Past the grace, what is left has been sent SIGKILL.
        let deadline = Instant::now() + QUIT_STOP_GRACE + Duration::from_millis(200);
        while Instant::now() < deadline && jobs.iter().any(|job| job.lock().exit.is_none()) {
            std::thread::sleep(Duration::from_millis(50));
        }
        for job in &jobs {
            job.end(core, &mut job.lock());
        }
    }

    /// Drops the chat's jobs that have ended, as the chat is deleted.
    fn forget(&self, chat_id: &str) {
        self.lock()
            .retain(|_, job| job.chat_id != chat_id || job.lock().exit.is_none());
    }

    /// The chat's jobs in the background, one a line.
    fn list(&self, chat_id: &str) -> String {
        let mut jobs: Vec<Arc<Job>> = self
            .lock()
            .values()
            .filter(|job| job.chat_id == chat_id && job.lock().listed.is_some())
            .cloned()
            .collect();
        if jobs.is_empty() {
            return "No background jobs".into();
        }
        jobs.sort_by_key(|job| job.id.parse::<u64>().unwrap_or(0));
        jobs.iter()
            .map(|job| {
                let state = job.lock();
                let status = match state.exit {
                    None if state.stopped => "stopping".into(),
                    None => "running".into(),
                    Some(_) if state.stopped => "stopped".into(),
                    Some(Some(code)) => format!("exited with code {code}"),
                    Some(None) => "ended by a signal".into(),
                };
                format!("{}\t{status}\t{}", job.id, job.command)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Runs one of [`TOOLS`] for the call `from`. `stopped` turns true once the turn is stopped.
pub(in crate::core::orchestration) fn call(
    core: &Arc<Core>,
    from: &Origin,
    tool: &str,
    args: &Value,
    stopped: &dyn Fn() -> bool,
) -> Result<String, Error> {
    let jobs = &core.runner.jobs;
    let named = || {
        let id = args["job_id"]
            .as_str()
            .map(String::from)
            .or_else(|| args["job_id"].as_u64().map(|n| n.to_string()))
            .ok_or_else(|| "job_id is required".to_string())?;
        jobs.get(&from.chat_id, &id).ok_or_else(|| {
            format!(
                "There is no job {id}: jobs end when Patchwork closes, so start it again if \
                     it was cut off"
            )
        })
    };
    match tool {
        "bash" => bash(core, from, args, stopped),
        "job_output" => {
            let job = named()?;
            if args["wait"] == true {
                let wait = args["timeout_ms"]
                    .as_u64()
                    .unwrap_or(WAIT_MS)
                    .min(MAX_WAIT_MS);
                let deadline = Instant::now() + Duration::from_millis(wait);
                let mut state = job.lock();
                while state.exit.is_none() && Instant::now() < deadline && !stopped() {
                    state = job
                        .changed
                        // Wakes to check `stopped` even when the job sends no change.
                        .wait_timeout(state, Duration::from_millis(50))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                }
            }
            let report = job.report();
            // A job that has ended and been read in full has nothing more to give, so its
            // output is not kept for the rest of the run.
            let state = job.lock();
            if state.exit.is_some()
                && state.open == 0
                && !job.range.running()
                && state.read >= state.cut + state.output.len()
            {
                drop(state);
                jobs.lock().remove(&job.id);
            }
            Ok(report)
        }
        "job_kill" => {
            let job = named()?;
            Ok(if job.stop() {
                format!("Requested cancellation of job {}", job.id)
            } else {
                format!("Job {} had already finished", job.id)
            })
        }
        "job_list" => Ok(jobs.list(&from.chat_id)),
        _ => Err(format!("Unknown tool {tool}").into()),
    }
}

/// Runs the bash tool's command. One still running at its time limit, or asked to run in the
/// background, moves to the background as a job; one the turn's stop reaches first is stopped.
fn bash(
    core: &Arc<Core>,
    from: &Origin,
    args: &Value,
    stopped: &dyn Fn() -> bool,
) -> Result<String, Error> {
    let command = args["command"]
        .as_str()
        .ok_or_else(|| "command is required".to_string())?;
    let timeout = args["timeout"]
        .as_u64()
        .unwrap_or(BASH_TIMEOUT)
        .clamp(1, MAX_BASH_TIMEOUT);
    // A command sent to the background leaves the shell to the commands that wait for theirs.
    let keep = args["run_in_background"] != true;
    let mut cmd = bash_command(
        command,
        Path::new(&from.root),
        &shell_file(&from.chat_id),
        keep,
    )?;
    cmd.envs(core.worktree_env(&from.root))
        .envs(crate::git::long_paths_env());
    let (mut child, range) = contained::spawn(cmd, Stdio::null())
        .map_err(|e| format!("Failed to run the command: {e}"))?;
    let (Some(out), Some(err)) = (child.stdout.take(), child.stderr.take()) else {
        range.stop();
        return Err("The command's output is unavailable".into());
    };
    let jobs = &core.runner.jobs;
    let job = Arc::new(Job {
        id: (jobs.next.fetch_add(1, Ordering::Relaxed) + 1).to_string(),
        chat_id: from.chat_id.clone(),
        tool_id: from.tool_id.clone(),
        command: command.into(),
        started_at: now_ms(),
        range,
        state: Mutex::new(State {
            open: 2,
            ..State::default()
        }),
        changed: Condvar::new(),
    });
    {
        let mut held = jobs.lock();
        prune_ended(&mut held, &job.chat_id);
        held.insert(job.id.clone(), Arc::clone(&job))
    };
    job.read(Arc::clone(core), out);
    job.read(Arc::clone(core), err);
    job.watch(Arc::clone(core), child);
    // Checked once the job is held, so a stop either sees it there or is seen here.
    if stopped() {
        job.stop();
        return Err("The turn was stopped, and the command with it".into());
    }
    if args["run_in_background"] == true {
        job.list(core, &from.message_id);
        return Ok(format!(
            "Started background job {}. Read its output with job_output.",
            job.id
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let mut exited_at = None;
    let mut state = job.lock();
    loop {
        if let Some(code) = state.exit {
            let at = *exited_at.get_or_insert_with(Instant::now);
            // A process the command left running can hold the pipes open; its output so far is
            // kept, and it stays held until the app quits.
            if state.open == 0 || at.elapsed() >= PIPE_GRACE {
                let text = state.take_new();
                drop(state);
                if !job.range.running() {
                    jobs.lock().remove(&job.id);
                }
                return outcome(&text, code);
            }
        } else if stopped() {
            drop(state);
            job.stop();
            return Err("The turn was stopped, and the command with it".into());
        } else if Instant::now() >= deadline {
            let text = state.take_new();
            drop(state);
            job.list(core, &from.message_id);
            let text = text.trim_end();
            return Ok(format!(
                "{text}\n\n[still running after {timeout} s; moved to background job {id}. It keeps \
                 running: read its output with job_output, which waits up to {wait} s for it to \
                 end, and stop it with job_kill. Don't start it again or wait for it in a loop.]",
                id = job.id,
                wait = MAX_WAIT_MS / 1000,
            )
            .trim_start()
            .into());
        }
        state = job
            .changed
            // Wakes to check the deadline even when the job sends no change.
            .wait_timeout(state, Duration::from_millis(50))
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

/// Drops `chat_id`'s ended jobs past the newest [`KEPT_ENDED`], so output the model never came
/// back for is not held until the chat is deleted.
fn prune_ended(jobs: &mut HashMap<String, Arc<Job>>, chat_id: &str) {
    let mut ended: Vec<(u64, String)> = jobs
        .values()
        .filter(|job| {
            let state = job.lock();
            job.chat_id == chat_id
                && state.exit.is_some()
                && state.open == 0
                && !job.range.running()
        })
        .map(|job| (job.started_at, job.id.clone()))
        .collect();
    if ended.len() <= KEPT_ENDED {
        return;
    }
    ended.sort_unstable();
    for (_, id) in &ended[..ended.len() - KEPT_ENDED] {
        jobs.remove(id);
    }
}
