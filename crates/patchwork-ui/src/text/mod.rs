//! Patchwork's text: Markdown through quilt-base's text view, syntax highlighting, selection, and
//! how times, sizes and paths are written.

pub mod format;
pub mod highlight;
pub mod links;
pub mod markdown;
pub mod selection;

pub use format::{
    base_name, compact_elapsed, dir_name, display_title, effort_label, format_clock, format_date,
    format_relative, format_tokens, full_elapsed, resets_in, slug_file_name,
};
