//! Queueing tasks, and working through a project's queue on a thread of its own.

use std::sync::{Arc, Weak};
use std::time::Duration;

use super::{MergeStage, Stage};
use crate::core::worktree::Queued;
use crate::core::{Core, Error};

/// How often the queue looks whether a task it waits for is at rest.
const POLL: Duration = Duration::from_secs(1);

/// The most of a failed check's output its agent is sent, in characters. The end names the failures.
const MAX_OUTPUT: usize = 6_000;

const FROM: &str = "This message is from Patchwork's merge queue, not from the user.";

impl Core {
    /// Queues task `chat_id` to be merged into its project, after the reply it may be writing.
    ///
    /// # Errors
    ///
    /// Returns an error when the task has no worktree, or is queued already.
    pub fn queue_merge(self: &Arc<Self>, chat_id: &str) -> Result<(), Error> {
        if self.chat_worktree(chat_id).is_none() {
            return Err("This task doesn't have a worktree".into());
        }
        let project = self
            .chat(chat_id)?
            .project_id
            .ok_or("This task has no project")?;
        let (added, starts) = self.merge_queue.with(|q| {
            let added = q.add(chat_id, &project);
            (added, added && q.running.insert(project.clone()))
        });
        if !added {
            return Err("This task is in the merge queue already".into());
        }
        if starts {
            let core = Arc::downgrade(self);
            std::thread::spawn(move || work_through(&core, &project));
        }
        Ok(())
    }

    /// Takes task `chat_id` out of the merge queue, unless it is being merged now.
    pub fn leave_merge_queue(&self, chat_id: &str) {
        self.merge_queue.with(|q| q.leave(chat_id));
    }

    /// Takes every task out of the merge queue, as the app quits.
    pub(crate) fn empty_merge_queue(&self) {
        self.merge_queue.with(|q| q.entries.clear());
    }

    /// Where task `chat_id` stands in the merge queue, None when it isn't in it.
    #[must_use]
    pub fn merge_stage(&self, chat_id: &str) -> Option<MergeStage> {
        self.merge_queue.with(|q| q.stage(chat_id))
    }

    /// What came of task `chat_id`'s time in the merge queue, told once: the branch it was merged
    /// into, or why it wasn't.
    #[must_use]
    pub fn take_merge_outcome(&self, chat_id: &str) -> Option<Result<String, String>> {
        self.merge_queue.with(|q| q.ended.remove(chat_id))
    }

    /// Gives task `chat_id` its turn, and returns whether something came of it.
    fn merge_turn(self: &Arc<Self>, chat_id: &str) -> bool {
        let set = |stage| {
            self.merge_queue.with(|q| {
                if let Some(entry) = q.get(chat_id) {
                    entry.stage = stage;
                }
            });
        };
        let came = self.merge_queued(chat_id, &|doing| set(Stage::Now(doing)), &|| {
            self.merge_stage(chat_id).is_none()
        });
        let end = |came| self.merge_queue.with(|q| q.end(chat_id, came));
        match came {
            Ok(Queued::Merged(into)) => {
                log::info!(chat:% = chat_id; "the merge queue merged {{chat}}");
                end(Ok(into));
            }
            Ok(Queued::Later) => {
                set(Stage::Waiting);
                return false;
            }
            Ok(Queued::Left) => {}
            Ok(Queued::Conflict {
                commit,
                from,
                files,
            }) => {
                let files = files.join(", ");
                self.give_back(
                    chat_id,
                    &commit,
                    format!(
                        "{FROM} Merging this task into {from} would conflict in {files}. Merge \
                         {from} into this branch, resolve the conflicts so that what both sides \
                         were for still works, and commit the result. The queue tries again when \
                         your reply ends. If only the user can tell what should win, commit \
                         nothing and ask them."
                    ),
                    &format!("It conflicts in {files}"),
                );
            }
            Ok(Queued::Failing {
                commit,
                command,
                output,
            }) => self.give_back(
                chat_id,
                &commit,
                format!(
                    "{FROM} With the project's branch brought in, `{command}` fails on this task's \
                     branch, so it wasn't merged. Find out why, fix it and commit the result; \
                     don't weaken the checks. The queue tries again when your reply ends. If this \
                     task didn't cause it, commit nothing and say so. The end of its \
                     output:\n\n```\n{}\n```",
                    ending(&output)
                ),
                &format!("{command} fails"),
            ),
            Err(e) => end(Err(e.to_string())),
        }
        true
    }

    /// Sends task `chat_id`, at `commit`, back to its agent with `message`, or ends its time in the
    /// queue with `problem` when that is no use.
    fn give_back(self: &Arc<Self>, chat_id: &str, commit: &str, message: String, problem: &str) {
        if let Err(why) = self.merge_queue.with(|q| q.give_back(chat_id, commit)) {
            let problem = format!("{problem}, {why}");
            self.merge_queue.with(|q| q.end(chat_id, Err(problem)));
            return;
        }
        if let Err(e) = self.send_message(chat_id.to_owned(), message, Vec::new(), false) {
            let problem = format!("{problem}, and its agent can't be asked: {e}");
            self.merge_queue.with(|q| q.end(chat_id, Err(problem)));
        }
    }
}

/// The end of `output`, as much as an agent is sent.
fn ending(output: &str) -> &str {
    let output = output.trim();
    output
        .char_indices()
        .rev()
        .nth(MAX_OUTPUT - 1)
        .map_or(output, |(start, _)| &output[start..])
}

/// Gives the tasks in project `project_id`'s queue their turns until none is left.
fn work_through(core: &Weak<Core>, project_id: &str) {
    loop {
        let Some(core) = core.upgrade() else {
            return;
        };
        let Some(queued) = core.merge_queue.with(|q| q.next(project_id)) else {
            return;
        };
        let ready = queued
            .into_iter()
            .find(|(id, returned)| core.queue_ready(id, *returned));
        if !ready.is_some_and(|(id, _)| core.merge_turn(&id)) {
            drop(core);
            std::thread::sleep(POLL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_is_sent_the_end_of_the_output() {
        assert_eq!(ending(" short \n"), "short");
        let long = format!("start{}", "é".repeat(MAX_OUTPUT));
        assert_eq!(ending(&long), "é".repeat(MAX_OUTPUT));
    }
}
