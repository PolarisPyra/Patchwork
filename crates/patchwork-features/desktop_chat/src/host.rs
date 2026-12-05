//! What the composer reads from the window it sits in, and what it asks the window to do.

// Rust guideline compliant 2026-10-09

use gpui::{AnyElement, App, FocusHandle, Window};
use patchwork_client::local::core::chats::{Attachment, Chat, NewChat};
use patchwork_client::local::core::projects::Project;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::Theme;

/// The worktree's pieces the window draws for the composer: its strip, the files it changed,
/// the worktree picker, and the line that says how the chat's folder works.
pub struct WorktreeParts {
    /// The worktree's status strip, while the chat has one.
    pub strip: Option<AnyElement>,
    /// The files the worktree changed.
    pub files: Option<AnyElement>,
    /// The worktree picker on the composer's outer row.
    pub pick: AnyElement,
    /// What the chat's folder is, while there is something to say about it.
    pub told: Option<AnyElement>,
}

impl std::fmt::Debug for WorktreeParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorktreeParts")
            .field("strip", &self.strip.is_some())
            .field("files", &self.files.is_some())
            .field("told", &self.told.is_some())
            .finish_non_exhaustive()
    }
}

/// A message the composer sends into the open chat, or into a new chat made with `new`.
#[derive(Debug)]
pub struct Outgoing {
    /// What is written.
    pub text: String,
    /// What is attached.
    pub attachments: Vec<Attachment>,
    /// The chat to make when none is open.
    pub new: NewChat,
    /// The custom agent the chat runs as.
    pub role: Option<String>,
    /// Waits for the running turn rather than steering it.
    pub queue: bool,
}

/// A place the `@` menu offers in place of the project's files, as on the orchestrator page.
#[derive(Debug, Clone)]
pub struct Mention {
    /// What the host is given back when it is picked.
    pub id: String,
    /// Its name.
    pub label: String,
    /// What it is in, shown quieter after the name while a typed name narrows the list.
    pub detail: String,
    /// The icon before the name.
    pub icon: IconName,
    /// The places it holds, listed in a menu of its own beside it. One with any is not picked
    /// itself; a typed name finds them among the rest.
    pub children: Vec<Mention>,
    /// A line above it, starting a group.
    pub separated: bool,
}

/// The composer's view of the window: the open chat, its project, and the panels above the
/// composer that change what sending does.
pub trait ChatHost {
    /// The open chat.
    fn chat<'a>(&self, cx: &'a App) -> Option<&'a Chat>;

    /// The project of the open chat, or the active one.
    fn project<'a>(&self, cx: &'a App) -> Option<&'a Project>;

    /// The SSH host the chat runs on; none is this computer.
    fn machine(&self, cx: &App) -> Option<String>;

    /// The project's folder is gone, so nothing can run.
    fn folder_missing(&self, cx: &App) -> bool;

    /// Messages wait for the running turn.
    fn has_queued(&self, cx: &App) -> bool;

    /// A queued message is being edited in the composer.
    fn editing_queued(&self, cx: &App) -> bool;

    /// The composer answers the agent's question.
    fn answering(&self, cx: &App) -> bool;

    /// Where the keys go when a menu closes and nothing else had them.
    fn focus(&self, cx: &App) -> Option<FocusHandle>;

    /// The worktree's pieces, drawn by the window.
    fn worktree(&self, t: &Theme, cx: &mut App) -> WorktreeParts;

    /// Answers the agent's question with `answer`.
    fn answer(&self, answer: String, cx: &mut App);

    /// Sends `message`, first asking what a new granular chat runs with when its project asks.
    fn send(&self, message: Outgoing, window: &mut Window, cx: &mut App);

    /// The composer offers to move the message to another project.
    fn picks_project(&self, _cx: &App) -> bool {
        true
    }

    /// What `@` lists in place of the project's files. None lists the files.
    fn mentions(&self, _cx: &App) -> Option<Vec<Mention>> {
        None
    }

    /// `@` picked the mention with `id`.
    fn mention(&self, _id: &str, _cx: &mut App) {}

    /// The background tasks another card lists, by tool call id, which the tasks chip leaves out.
    fn tasks_listed_elsewhere(&self, _cx: &App) -> Vec<String> {
        Vec::new()
    }
}

/// What the composer asks of the window.
#[derive(Clone, Debug)]
pub enum ChatEvent {
    /// Stop the running reply.
    Stop,
    /// Steer the running reply with the first queued message.
    SteerFirstQueued,
    /// Put the last queued message into the composer to edit.
    EditLatestQueued,
    /// Save the queued message being edited.
    UpdateQueued,
    /// Put this queued message into the composer to edit.
    EditQueued(String),
    /// Put back the draft the edit of a queued message set aside.
    CancelQueuedEdit,
    /// Steer the running reply with this queued message.
    SteerQueued(String),
    /// Take this queued message back.
    RemoveQueued(String),
    /// Send the queued messages on, with no reply running.
    SendQueued,
    /// Close the usage popover.
    DismissUsage,
    /// Send a command to the agent, such as `/compact`.
    Command(&'static str),
    /// Start a new chat.
    NewChat,
    /// Open `Some` project's newest chat, or a new chat in no project.
    SelectProject(Option<String>),
    /// Read the chats again.
    Reload,
    /// Open Settings at a page.
    OpenSettings(&'static str),
    /// Stop the background task the agent gave this id.
    StopTask(String),
    /// Start again the background task, by its tool call's id, that Patchwork closing ended.
    RunAgain(String),
    /// Dismiss every background task Patchwork closing ended.
    DismissStopped,
}
