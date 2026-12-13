//! A multi-line plain-text field: the composer's editor. It takes text from the platform's input
//! method, so typing, pasting and composing in other scripts work, and wraps lines to its width.

mod blink;
mod element;
mod field;
mod history;
mod input;
mod keys;
mod markdown;
mod mouse;

pub use field::{
    Arrow, BackspaceEmpty, Changed, Edge, EditorDraft, Paste, Submitted, SubmittedBack, Tabbed,
    TextArea, bindings,
};
