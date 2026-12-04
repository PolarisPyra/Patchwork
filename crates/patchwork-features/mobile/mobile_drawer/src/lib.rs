//! Patchwork's phone menu and lists: the drawer that slides in from the left, the projects, a
//! project's chats, and the archived chats. Each asks the app to move between screens with an event.

pub mod archived;
pub mod chats;
pub mod drawer;
pub mod projects;
mod search;

pub use archived::{ArchivedEvent, ArchivedScreen};
pub use chats::{ChatsEvent, ChatsScreen};
pub use drawer::{DrawerEvent, DrawerScreen};
pub use projects::{ProjectsEvent, ProjectsScreen};
