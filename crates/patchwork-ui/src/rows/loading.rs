use gpui::component::Sizable as _;
use gpui::{Div, SharedString, div, prelude::*, px};
use crate::icons::Spinner;

use crate::Theme;

/// A list's placeholder while it is read: a spinner and what is being read, at a row's height so
/// the rows that replace it don't shift the pane.
pub fn loading_row(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_2p5()
        .text_color(t.text_muted)
        .child(Spinner::new().with_size(px(14.)).color(t.text_muted))
        .child(text.into())
}
