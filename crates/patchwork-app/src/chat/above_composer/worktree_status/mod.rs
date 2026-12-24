//! The status above the composer of a task that works in its own worktree: what it changed that
//! the project doesn't have yet, how far behind the project it is, and Merge, Update and Discard.
//!
//! Its files open on their diffs, and its menu copies or opens its folder.

use crate::window::Workspace;
use std::time::Duration;

use patchwork_client::local::core::merge_queue::MergeStage;
use patchwork_client::local::core::worktree::WorktreeState;
use patchwork_client::local::core::{Core, Error};

use crate::chat::window::{is_working};

/// The tallest the list of files grows before it scrolls.
const FILES_MAX_HEIGHT: f32 = 140.;

/// How often a queued task's place in the merge queue is read again.
const QUEUE_POLL: Duration = Duration::from_secs(1);

/// What the strip does to the task's worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Merge,
    Update,
    Discard,
    SwitchBack,
    CleanUp,
}

impl Step {
    fn busy(self) -> &'static str {
        match self {
            Self::Merge => "Merging…",
            Self::Update => "Updating…",
            Self::Discard => "Discarding…",
            Self::SwitchBack => "Switching back…",
            Self::CleanUp => "Cleaning up…",
        }
    }

    /// Runs the step on task `id`, and returns what to tell the user when it went through.
    /// `waiting` is called when another merge holds a merge up.
    fn run(self, core: &Core, id: &str, waiting: impl FnOnce()) -> Result<Option<String>, Error> {
        match self {
            Self::Merge => core
                .merge_chat(id, waiting)
                .map(|into| Some(format!("Merged into {into}"))),
            Self::Update => core
                .update_worktree(id)
                .map(|from| Some(format!("Brought in {from}"))),
            Self::Discard => core.discard_chat_changes(id).map(|()| None),
            Self::SwitchBack => core.restore_worktree_branch(id).map(|()| None),
            Self::CleanUp => core
                .clean_up_worktree(id)
                .map(|_| Some("Cleaned up".to_owned())),
        }
    }
}

/// The open task's worktree as last read, and what the strip is doing with it.
pub struct WorktreeStrip {
    /// The task, and what it looked like when its worktree was read, so a change reads it again.
    key: (String, usize, bool),
    state: Option<WorktreeState>,
    /// Why the task has no worktree although it was to get one, so it edits the project itself.
    failed: Option<String>,
    busy: Option<&'static str>,
    error: Option<String>,
    /// The last merge conflicted, so the strip offers to have the task resolve it.
    conflicted: bool,
    /// The last step ran out of time, so the strip offers to run it again.
    retry: Option<Step>,
    note: Option<String>,
    /// Where the task stands in the merge queue, None when it isn't in it.
    queued: Option<MergeStage>,
    open: bool,
    read: Read,
}

/// Where reading a task's worktree is: reads run one at a time, so a change while one is under
/// way waits for it and reads once more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Read {
    #[default]
    Done,
    Reading,
    /// The task changed while a read was under way.
    Again,
}

/// The key a task's worktree is read again on: its id, how many messages it has, and whether
/// it is working.
fn key_of(w: &Workspace) -> Option<(String, usize, bool)> {
    let chat = w.chat.as_ref()?;
    chat.project_id.as_ref()?;
    Some((chat.id.clone(), chat.messages.len(), is_working(chat)))
}

mod actions;
mod labels;
mod view;

pub use view::worktree_strip;
