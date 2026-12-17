//! What the canvas reads from the window that holds it, and what it asks of it.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{App, EventEmitter};
use patchwork_domain::chats::Message;
use patchwork_client::local::core::source_control::FileChange;

use crate::canvas::Canvas;

/// What the canvas reads from the window that holds it, as it is when the canvas draws.
pub trait CanvasHost {
    fn open_change(&self, root: &str, path: &str, window: &mut gpui::Window, cx: &mut App);

    /// The open chat's message `id`, as it is now.
    fn message(&self, id: &str, cx: &App) -> Option<Arc<Message>>;

    /// The file at `path` in the project's uncommitted changes.
    fn change(&self, path: &str, cx: &App) -> Option<FileChange>;

    /// The open chat's id, whose browser the Browser tab shows.
    fn chat_id(&self, cx: &App) -> Option<String>;
}

/// What the canvas asks of the window that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasEvent {
    /// The user closed the canvas.
    Close,
    LayoutChanged,
    /// An action on the file changed what Git holds, so Source Control reads it again.
    GitChanged,
    /// The user sent their review notes for the project.
    Review {
        /// The project the notes are about.
        project: String,
        /// The notes, as one message.
        text: String,
    },
    AddSnippet(String),
    /// The user added the Browser tab's page to their message.
    AddPage {
        /// A link to the page.
        text: String,
        /// A picture of the page as it was shown.
        picture: Option<PathBuf>,
    },
}

impl EventEmitter<CanvasEvent> for Canvas {}
