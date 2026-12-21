//! The box a message is written in, as the web redesign draws it.
//!
//! The chat's project and machine are on the outer frame, then a card with the files attached,
//! the editor, and a footer of the "+" menu, the model picker with its effort, the context ring,
//! access, stop and send.

pub mod access_picker;
pub mod account_picker;
pub mod background;
pub mod agent_picker;
pub mod chips;
pub mod footer;
pub mod handoff;
pub mod menus;
pub mod model_notice;
pub mod model_picker;
pub mod secret_notice;
mod prompts;
pub mod recall;
pub mod layout;
pub mod send;
pub mod sigil_menu;
pub mod draft;
pub mod plan;
pub mod queued;
pub mod workspace_row;
#[cfg(feature = "voice")]
pub(crate) mod voice;

pub use draft::{Composer, Picks};
