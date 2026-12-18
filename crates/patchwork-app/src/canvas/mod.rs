//! The file panel right of the chat: a file's code, its diff, or a Markdown file's source to edit, with the
//! file's name, its actions, and its staged state.
//!
//! The canvas reads the open chat and the project's changes through [`CanvasHost`], and asks
//! the window to close it, reread Git or send a review with [`CanvasEvent`].

pub(crate) use diff::view::DiffMode;

pub(crate) const LAYOUT_KEY: &str = "canvas.diff.layout";

#[derive(Default)]
pub(crate) struct Layout(pub DiffMode);

impl gpui::Global for Layout {}

mod body;
mod browser;
mod conflicts;
mod diff;
mod file_actions;
mod header;
mod history;
mod host;
mod layout;
mod markdown;
mod open_file;

pub use host::{CanvasEvent, CanvasHost};
pub use open_file::{Canvas, CanvasTab};
