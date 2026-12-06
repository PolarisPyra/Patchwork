//! The merge queue: tasks the person queued go into their project one at a time, each with the
//! project's branch brought in and the project's checks passing.
//!
//! One that conflicts or fails goes back to its agent, which is asked to fix it, and its next turn
//! comes when the agent has answered. Nothing is pushed. The queue is kept in memory, so nothing is
//! merged after a restart that the person didn't queue since.

mod run;

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::core::system::Locked;
use crate::core::worktree::Doing;

/// How often a task goes back to its agent before it leaves the queue for the person to see to.
const MAX_RETURNS: u8 = 2;

/// Where a queued task stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeStage {
    /// It waits for its agent to finish, or for the tasks before it, this many.
    Waiting {
        ahead: usize,
    },
    Updating,
    Checking,
    Merging,
    /// Its agent was asked to fix what stopped it.
    Returned,
}

#[derive(Debug, Clone)]
struct Entry {
    chat_id: String,
    project_id: String,
    stage: Stage,
    returns: u8,
    /// The commit it last went back to its agent with.
    returned: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Waiting,
    Now(Doing),
    Returned,
}

#[derive(Debug, Default)]
struct State {
    /// The queued tasks of every project, in order.
    entries: Vec<Entry>,
    /// What came of tasks that left the queue, until the window says so.
    ended: HashMap<String, Result<String, String>>,
    /// The projects whose queue is being worked through.
    running: HashSet<String>,
}

impl State {
    fn get(&mut self, chat_id: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.chat_id == chat_id)
    }

    /// Where task `chat_id` stands, None when it isn't queued.
    fn stage(&self, chat_id: &str) -> Option<MergeStage> {
        let at = self.entries.iter().position(|e| e.chat_id == chat_id)?;
        let entry = &self.entries[at];
        Some(match entry.stage {
            Stage::Waiting => MergeStage::Waiting {
                ahead: self.entries[..at]
                    .iter()
                    .filter(|e| e.project_id == entry.project_id && e.stage != Stage::Returned)
                    .count(),
            },
            Stage::Now(Doing::Updating) => MergeStage::Updating,
            Stage::Now(Doing::Checking) => MergeStage::Checking,
            Stage::Now(Doing::Merging) => MergeStage::Merging,
            Stage::Returned => MergeStage::Returned,
        })
    }

    /// Queues task `chat_id`, false when it is queued already.
    fn add(&mut self, chat_id: &str, project_id: &str) -> bool {
        if self.get(chat_id).is_some() {
            return false;
        }
        self.ended.remove(chat_id);
        self.entries.push(Entry {
            chat_id: chat_id.into(),
            project_id: project_id.into(),
            stage: Stage::Waiting,
            returns: 0,
            returned: None,
        });
        true
    }

    /// Takes task `chat_id` out, unless it is being merged.
    fn leave(&mut self, chat_id: &str) {
        self.entries
            .retain(|e| e.chat_id != chat_id || e.stage == Stage::Now(Doing::Merging));
    }

    /// Ends task `chat_id`'s time in the queue, keeping what came of it for the window.
    fn end(&mut self, chat_id: &str, came: Result<String, String>) {
        let before = self.entries.len();
        self.entries.retain(|e| e.chat_id != chat_id);
        // One that was taken out has nothing to say.
        if self.entries.len() < before {
            self.ended.insert(chat_id.into(), came);
        }
    }

    /// The queued tasks of project `project_id`, in order, and whether each went back to its agent.
    /// None, with the work on them over, when there are none.
    fn next(&mut self, project_id: &str) -> Option<Vec<(String, bool)>> {
        let queued: Vec<_> = self
            .entries
            .iter()
            .filter(|e| e.project_id == project_id)
            .map(|e| (e.chat_id.clone(), e.stage == Stage::Returned))
            .collect();
        if queued.is_empty() {
            self.running.remove(project_id);
            return None;
        }
        Some(queued)
    }

    /// Has task `chat_id` go back to its agent with `commit`, or says why it doesn't: that it did
    /// too often, or that its agent did nothing about it the last time.
    fn give_back(&mut self, chat_id: &str, commit: &str) -> Result<(), &'static str> {
        let entry = self.get(chat_id).ok_or("it left the queue")?;
        if entry.returned.as_deref() == Some(commit) {
            return Err("and its agent committed nothing about it; see its reply");
        }
        if entry.returns >= MAX_RETURNS {
            return Err("though its agent was asked twice");
        }
        entry.returns += 1;
        entry.returned = Some(commit.into());
        entry.stage = Stage::Returned;
        Ok(())
    }
}

/// The tasks queued to be merged.
#[derive(Debug, Default)]
pub(crate) struct MergeQueue(Mutex<State>);

impl MergeQueue {
    fn with<T>(&self, change: impl FnOnce(&mut State) -> T) -> T {
        change(&mut self.0.locked())
    }
}
