//! Source Control: the commit box, the changed files, and the
//! commit graph, each pane closing on its header and the divider between them dragged.

mod git_status;
mod git_commands;
mod file_groups;
mod commit_box;
mod commit_graph;
mod commit_details;
mod file_list;
mod ref_pickers;
mod panes;
mod header_menu;
mod host;
mod warning;

pub(crate) use warning::git_warning;

pub use git_status::{ChangesView, Refresh};
pub use host::{SourceControlEvent, SourceControlHost};
