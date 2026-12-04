//! Markdown as the chat draws it, through gpui-kit's Markdown view.
//!
//! Each text is drawn by a kit [`TextView`](gpui::base::text::TextView) over a
//! [`TextViewState`](gpui::base::text::TextViewState) kept under the text's key, so find in chat
//! can search the text the view renders and mark its matches there. Fenced code is highlighted
//! with Patchwork's grammars and carries its language and a copy button; links open files in the
//! file panel and addresses in the browser.

// Rust guideline compliant 2026-10-09

mod chips;
mod find;
mod parts;
mod plain;
mod store;
mod tree;
mod view;

#[doc(inline)]
pub use chips::{plain_with_chips, with_chips};
#[doc(inline)]
pub use find::{Found, find_in};
#[doc(inline)]
pub use parts::parts_of;
#[doc(inline)]
pub use plain::plain_text;
#[doc(inline)]
pub use store::{found_in, is_parsing, mark_found, reveal};
pub(crate) use chips::chip_spans;
pub(crate) use store::show_all_selected;
#[doc(inline)]
pub use view::{Markdown, code_label, markdown, markdown_part, user_markdown};
