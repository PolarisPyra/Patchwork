//! One file's diff, each change with its Note, Discard and Stage buttons, and the review notes for
//! the agent under the lines they are about.

mod parse;
mod review;
mod hunks;
mod toolbar;

pub use review::{Review, review_message, Draft};
pub(crate) use parse::{Parsed, parse};

pub(super) mod view;
