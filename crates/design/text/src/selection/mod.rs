//! Selecting text that is only read.
//!
//! The chat's Markdown is selected through gpui-kit's window-wide text selection: a drag marks
//! text across messages, a double click a word, and Ctrl+C copies what is marked.
//!
//! Only one selection is kept at a time across the chat, the text fields and the terminal:
//! [`claim`] makes one the latest, and the others drop theirs.

// Rust guideline compliant 2026-10-09

mod marks;
mod owner;
mod text;

pub(crate) use marks::forget_all_text;
#[doc(inline)]
pub use marks::{
    ClearSelection, CopySelection, SelectAllText, bindings, clear, copy, copy_text, has_marks,
    select_all, selected_text,
};
#[doc(inline)]
pub use owner::{Owner, claim, from_primary, owner, to_primary};
#[doc(inline)]
pub use text::word_at;
