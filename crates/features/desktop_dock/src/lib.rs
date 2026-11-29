//! The dock under the chat: its tabs for the terminal, the logs and, with computer use on, the
//! screen.
//!
//! It stays alive while closed, so its shells keep running and it keeps its tab. Each view is a
//! [`DockPanel`] in the window's gpui-kit dock area, which draws the tabs, resizes and zooms the
//! dock, and decides when it opens; this crate draws the views and runs what is in them.
//!
//! | File | Holds |
//! |---|---|
//! | `open_tabs.rs` | The dock's state, its tabs, and showing or hiding it |
//! | `panel.rs` | Each view as a gpui-kit dock panel |
//! | `tabs.rs` | Each view's tools, and the terminals' tabs |
//! | `layout.rs` | Each view drawn |
//! | `menus.rs` | Filling the dock's dropdown menus as they open |
//! | `height.rs` | Its height, kept between launches |
//! | `terminal/` | The terminal tab: shells, their screens, keys, selection and find |
//! | `logs.rs` | The Output tab |
//! | `screen.rs` | The Screen tab |

// Rust guideline compliant 2026-11-28

#![expect(
    clippy::unused_self,
    reason = "a view acts through its `Context<Self>`, so some of its methods never read the view itself"
)]

mod height;
mod layout;
mod logs;
mod menus;
mod open_tabs;
mod panel;
mod screen;
mod tabs;
mod terminal;

pub use height::{PANEL_DEFAULT, keep_height, kept_height};
pub use open_tabs::{Dock, DockEvent, DockTab};
pub use panel::DockPanel;
