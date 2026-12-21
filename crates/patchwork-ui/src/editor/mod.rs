//! A plain-text field: the composer's editor and every form field.
//!
//! `Input` and `Textarea` draw it as a form field. It takes text from the platform's input
//! method, so typing, pasting and composing in other scripts work, and wraps lines to its width.

mod blink;
mod element;
mod field;
mod form;
mod frame;
mod history;
mod input;
mod keys;
mod markdown;
mod mouse;

pub use field::{
    Arrow, BackspaceEmpty, Changed, Edge, EditorDraft, Paste, PastePlain, Submitted, SubmittedBack,
    Tabbed, TextArea, bindings,
};
pub use form::InputEvent;
pub use frame::{Input, Textarea};
/// The field's actions that owners listen for: Up and Down to move a list's highlight, and
/// Backspace in an empty form field.
pub use field::{Backspace, Down, Up};
