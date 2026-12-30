//! Markdown as the chat draws it, through quilt-base's Markdown view.
//!
//! Each text is drawn by a kit [`TextView`](quilt_base::text::TextView) over a
//! [`TextViewState`](quilt_base::text::TextViewState) kept under the text's key, so find in chat
//! can search the text the view renders and mark its matches there. Fenced code is highlighted
//! with Patchwork's grammars and carries its language and a copy button; links open files in the
//! file panel and addresses in the browser.

mod chips;
mod file_links;
mod inspector;
mod find;
mod parts;
mod plain;
mod store;
mod tree;
mod view;

#[doc(inline)]
pub use chips::{chip_spans, plain_with_chips, with_chips, word_spans};
#[doc(inline)]
pub use find::{Found, find_in};
#[doc(inline)]
pub use parts::{extend_parts, parts_of};
#[doc(inline)]
pub use plain::plain_text;
#[doc(inline)]
pub use store::{clear_search_cache, found_in, is_cached, is_parsing, mark_found, reveal};
pub(crate) use store::show_all_selected;
#[doc(inline)]
pub use view::{
    Markdown, code_label, copy_as_plain_text, markdown, markdown_part, set_copy_as_plain_text,
    user_markdown,
};
