//! The small button the strips above the composer share.

use gpui::component::button::Button;
use gpui::{div, prelude::*, px};
use patchwork_ui::{Theme, fs_xs, radius_sm};

/// A small button on a strip above the composer.
#[must_use]
pub fn strip_action(id: &'static str, label: &'static str, t: &Theme) -> Button {
    // The default variant hovers in the strip's hover fill and keeps its border.
    patchwork_ui::button(id)
        .accessibility_label(label)
        .flex_none()
        .h_6()
        .px_2p5()
        .rounded(px(radius_sm()))
        .border_color(t.border_strong)
        .bg(t.bg_editor)
        .text_color(t.text)
        .child(div().text_size(px(fs_xs())).child(label))
}
