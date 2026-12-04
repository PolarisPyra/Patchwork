//! Selecting text that is only read.
//!
//! The chat's Markdown is selected through gpui-kit's window-wide text selection: a drag marks
//! text across messages, a double click a word and Ctrl+A the whole chat, and gpui-kit's root
//! copies what is marked on Ctrl+C.
//!
//! Only one selection is kept at a time across the chat, the text fields and the terminal:
//! [`claim`] makes one the latest, and the others drop theirs.

// Rust guideline compliant 2026-11-30

mod marks;
mod owner;
mod text;

#[doc(inline)]
pub use marks::{ClearSelection, SelectAllText, bindings, clear, select_all, whole_chat};
#[doc(inline)]
pub use owner::{Owner, claim, from_primary, owner, to_primary};
#[doc(inline)]
pub use text::word_at;
