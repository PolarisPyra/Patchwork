//! Running the check command for a reply: who may start a run, the run itself, and what the
//! reply's card shows while it runs and once it ends.

use crate::core::system::Locked;
use crate::core::Error;
use std::sync::Arc;
use std::time::Duration;

use crate::core::orchestration::publish;

use crate::core::events::ChatEvent;
use crate::core::persistence::Store;
use crate::core::system::now_ms;
use crate::core::chats::{CheckStatus, MessageStatus, TurnChecks};
use crate::core::Core;

use super::{KEEP, LIMIT, failures, run, tests_ran, Command};

/// Most failures listed for one run.
const MOST: usize = 12;

impl Core {
    /// Runs the project's check command for the reply `message_id` of `chat_id`, on a thread of
    /// its own, publishing each change as it happens. The person's explicit request, so it runs
    /// even for a project whose checks are otherwise off.
    ///
    /// # Errors
    ///
    /// Returns an error when the checks are already running for this reply.
    pub fn run_checks(self: &Arc<Self>, chat_id: &str, message_id: &str) -> Result<(), Error> {
        let claim =
            claim(self, message_id).ok_or("The checks are still running for this reply.")?;
        let (core, chat, message) = (
            Arc::clone(self),
            chat_id.to_string(),
            message_id.to_string(),
        );
        std::thread::spawn(move || {
            check_turn(&core, &chat, &message, true);
            drop(claim);
        });
        Ok(())
    }

    /// Runs the checks after a turn, unless the project's checks are off or it has nothing to run.
    /// Called once the turn's reply is saved, off the turn's thread.
    pub fn check_after_turn(self: &Arc<Self>, chat_id: &str, message_id: &str) {
        // Read here as well as in `check_project`, so a project with its checks off costs no
        // chat at all, which is every project until one is turned on.
        if let Some(project_id) = project_of(self, chat_id)
            && !enabled(&self.store, &project_id)
        {
            return;
        }
        let Some(claim) = claim(self, message_id) else {
            return;
        };
        let (core, chat, message) = (
            Arc::clone(self),
            chat_id.to_string(),
            message_id.to_string(),
        );
        std::thread::spawn(move || {
            check_turn(&core, &chat, &message, false);
            drop(claim);
        });
    }
}

/// A reply's place among the core's running checks, given up when it is dropped.
struct Claim {
    core: Arc<Core>,
    message_id: String,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.core.checks_running.locked().remove(&self.message_id);
    }
}

/// Claims `message_id` for one run of its checks, or None while another run has it.
fn claim(core: &Arc<Core>, message_id: &str) -> Option<Claim> {
    if !core.checks_running.locked().insert(message_id.to_string()) {
        return None;
    }
    Some(Claim {
        core: Arc::clone(core),
        message_id: message_id.to_string(),
    })
}

/// Runs the project's check command for the reply `message_id` of `chat_id`, publishing the
/// result as it starts and again when it ends. Blocks for as long as the command runs, so it runs
/// on a thread of its own. `asked` is a person's explicit request: it runs a project's checks even
/// when they are off.
fn check_turn(core: &Arc<Core>, chat_id: &str, message_id: &str, asked: bool) {
    let Some(project_id) = project_of(core, chat_id) else {
        return;
    };
    let root = match core.project_root(&project_id) {
        Ok(root) => root,
        Err(e) => {
            log::warn!(error:% = e; "could not find the project to check: {{error}}");
            return;
        }
    };
    let emit = |checks: TurnChecks| {
        publish(
            core,
            chat_id,
            ChatEvent::ChecksRecorded {
                message_id: message_id.to_string(),
                checks,
            },
        );
    };
    check_project(&core.store, &project_id, &root, asked, now_ms(), &emit);
}

/// Checks the project at `root` and hands each card it comes to, in order, to `emit`: the running
/// one, then the result. Says nothing at all when the project has nothing to run, so a reply in a
/// folder without tests shows no checks rather than one that says it cannot be checked.
pub(super) fn check_project(
    store: &Store,
    project_id: &str,
    root: &str,
    asked: bool,
    at: u64,
    emit: &dyn Fn(TurnChecks),
) {
    let enabled = enabled(store, project_id);
    // Off, a reply says nothing about checks rather than carrying a card that says it was not
    // checked: the switch lives in Settings, and a card in every reply is not a way to find it.
    if !enabled && !asked {
        return;
    }
    // Asked for, a project answers even when it has nothing to run, saying what it looked for.
    let Some(found) = super::detect::command_at(root) else {
        if asked {
            emit(TurnChecks {
                status: CheckStatus::NotRun,
                command: None,
                duration_ms: 0,
                tests: None,
                failures: Vec::new(),
                output: None,
                note: Some(format!(
                    "No check command in this project. Looked for {}",
                    super::detect::looked_for()
                )),
                enabled,
                at,
            });
        }
        return;
    };
    emit(TurnChecks {
        status: CheckStatus::Running,
        command: Some(found.line.clone()),
        duration_ms: 0,
        tests: None,
        failures: Vec::new(),
        output: None,
        note: None,
        enabled,
        at,
    });
    emit(finish(found, root, at, enabled));
}

/// Runs `found` in `root`, with [`LIMIT`], and says what it made of it.
pub(super) fn finish(found: Command, root: &str, at: u64, enabled: bool) -> TurnChecks {
    finish_within(found, root, at, LIMIT, enabled)
}

/// [`finish`] with its time limit given, so a test can watch one run out.
pub(super) fn finish_within(
    found: Command,
    root: &str,
    at: u64,
    limit: Duration,
    enabled: bool,
) -> TurnChecks {
    match run(root, &found.line, limit) {
        Ok(outcome) => {
            let tests = tests_ran(&outcome.output);
            // A command that exits zero having run nothing is not evidence: `cargo test` in a
            // crate without tests, or `node --test` in a folder without test files, both say so
            // and both exit zero. Saying "passed" for that is the guess this exists to avoid.
            let empty = outcome.passed && tests == Some(0);
            let status = if outcome.timed_out {
                CheckStatus::TimedOut
            } else if empty {
                CheckStatus::NotRun
            } else if outcome.passed {
                CheckStatus::Passed
            } else {
                CheckStatus::Failed
            };
            let mut failures = if status == CheckStatus::Failed {
                failures(&outcome.output)
            } else {
                Vec::new()
            };
            failures.truncate(MOST);
            TurnChecks {
                status,
                command: Some(found.line.clone()),
                duration_ms: outcome.duration.as_millis() as u64,
                tests,
                failures,
                output: tail(&outcome.output),
                note: if outcome.timed_out {
                    Some(format!(
                        "It was still running after {}, so it was stopped, and whether it would \
                         have passed is unknown.",
                        describe(limit)
                    ))
                } else if empty {
                    Some("It exited zero without running any tests, so nothing was checked.".into())
                } else {
                    None
                },
                enabled,
                at,
            }
        }
        Err(e) => TurnChecks {
            status: CheckStatus::NotRun,
            command: Some(found.line),
            tests: None,
            duration_ms: 0,
            failures: Vec::new(),
            output: None,
            note: Some(e.to_string()),
            enabled,
            at,
        },
    }
}

/// The project a chat belongs to, or None for a chat without one.
fn project_of(core: &Core, chat_id: &str) -> Option<String> {
    core.store
        .with_chat_as_held(chat_id, |chat| chat.project_id.clone())
        .flatten()
}

/// Whether a reply's turn is one to check: it finished, and it changed files.
pub(crate) fn worth_checking(
    store: &Store,
    chat_id: &str,
    message_id: &str,
    status: MessageStatus,
) -> bool {
    if status != MessageStatus::Complete {
        return false;
    }
    // A subagent's own transcript is not a reply the person reads on its own, and its work is
    // part of the turn that started it: that turn checks, once.
    let checked = store.with_chat_as_held(chat_id, |chat| {
        if chat.project_id.is_none() || chat.parent.is_some() {
            return Some(false);
        }
        chat.messages
            .iter()
            .find(|m| m.id == message_id)
            .map(|m| !m.files.is_empty())
    });
    match checked {
        None => false,
        Some(Some(worth)) => worth,
        Some(None) => store
            .with_chat(chat_id, |chat| {
                if chat.project_id.is_none() || chat.parent.is_some() {
                    return false;
                }
                chat.messages
                    .iter()
                    .find(|m| m.id == message_id)
                    .is_some_and(|m| !m.files.is_empty())
            })
            .unwrap_or(false),
    }
}

/// A time limit in words: "5 minutes", "300 milliseconds".
fn describe(limit: Duration) -> String {
    let seconds = limit.as_secs();
    match seconds {
        0 => format!("{} milliseconds", limit.as_millis()),
        1 => "1 second".into(),
        2..=59 => format!("{seconds} seconds"),
        60 => "1 minute".into(),
        _ => format!("{} minutes", seconds / 60),
    }
}

/// The last [`KEEP`] bytes of `text` at a character boundary, with a line saying how much came
/// before when something was cut. None when it is empty.
pub(super) fn tail(text: &str) -> Option<String> {
    let text = text.trim_end();
    if text.is_empty() {
        return None;
    }
    if text.len() <= KEEP {
        return Some(text.to_string());
    }
    let mut start = text.len() - KEEP;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let cut = text[..start].lines().count();
    Some(format!(
        "…{cut} earlier lines, the end follows…\n{}",
        &text[start..]
    ))
}

/// Whether the project runs its checks after every task, from Settings. Off unless it was turned
/// on, so a project's test suite is not run behind the person's back, on every task, the first
/// time they open it.
pub(crate) fn enabled(store: &Store, project_id: &str) -> bool {
    store.settings().checks.on(project_id)
}
