//! The right-click menu of the sidebar's rows, the chat tabs and the panes: what it offers, what
//! each item does, removing rows, and exporting a chat.

mod export_chat;
mod items;
mod popup;
mod remove_rows;
mod target;

pub use export_chat::{chat_markdown, chat_text};
pub use target::{OpenMenu, Target};
