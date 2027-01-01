//! What the sidebar reads from the window that holds it, and what it asks of it.

use std::path::PathBuf;

use quilt::menu::PopupMenu;
use gpui::{AnyView, App, Context, EventEmitter, Window};
use patchwork_client::local::core::worktree::WorktreeMark;

use crate::sidebar::Sidebar;
use crate::sidebar::rows::Row;

/// The sidebar's default width.
pub const SIDEBAR_WIDTH: f32 = 320.;

/// The narrowest a drag makes the sidebar.
pub const SIDEBAR_MIN: f32 = 220.;

/// The widest a drag makes the sidebar.
pub const SIDEBAR_MAX: f32 = 480.;

/// The sidebar's views, one per activity bar icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The projects, their folders and tasks, and the chats.
    Tasks,
    /// Source Control's changes.
    Changes,
    /// What was archived.
    Archived,
}

/// What the sidebar reads from the window that holds it, as it is when the sidebar draws.
pub trait SidebarHost {
    /// The view the sidebar shows, or None while it is closed.
    fn view(&self, cx: &App) -> Option<View>;

    /// The open chat's id.
    fn open_chat(&self, cx: &App) -> Option<String>;

    /// The machine picked in the toolbar, by its SSH alias, or None for this computer.
    fn machine(&self, cx: &App) -> Option<String>;

    /// What task `chat`'s worktree needs from the user.
    fn worktree_mark(&self, chat: &str, cx: &App) -> Option<WorktreeMark>;

    fn has_draft(&self, chat: &str, cx: &App) -> bool;

    /// Source Control's view, which the Changes view shows.
    fn changes(&self, cx: &App) -> Option<AnyView>;

    /// The usage button at the sidebar's foot.
    fn usage(&self, window: &mut Window, cx: &mut App) -> Option<AnyView>;

    /// The account switcher at the sidebar's foot, beside the usage button.
    fn account_switcher(&self, window: &mut Window, cx: &mut App) -> Option<AnyView>;

    /// Fills `menu`, the right-click menu of `row`, with what the row offers.
    ///
    /// The kit calls it as the menu opens, after the press, so the sidebar is not being updated.
    /// `row` is already the picked rows when the right-clicked row is one of them.
    fn row_menu(
        &self,
        row: Row,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu;
}

/// What the sidebar asks of the window that holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum SidebarEvent {
    /// The search button was pressed.
    Search,
    /// Folders were dropped on the task list, each to become a project.
    AddFolders(Vec<PathBuf>),
    /// A chat's row was clicked.
    OpenChat(String),
    /// A chat's archive button was pressed.
    Archive(String),
    /// A project's or folder's new task button was pressed.
    NewChat {
        /// The project the task goes in.
        project: Option<String>,
        /// The folder in it the task goes in.
        folder: Option<String>,
    },
    /// The open folder button was pressed.
    OpenFolder,
    /// Something the chats or the settings hold changed, so the window reads them again.
    Changed,
    /// The rename field closed while it had the focus, which goes back to the window.
    FocusWindow,
}

impl EventEmitter<SidebarEvent> for Sidebar {}
