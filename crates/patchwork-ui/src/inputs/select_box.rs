use gpui::component::button::Button;
use gpui::{SharedString, div, prelude::*, px};
use crate::icons::{IconName, icon};

use crate::Theme;

/// A select-like button: a bordered box with what is picked and a caret.
///
/// Give it a menu with `.dropdown_menu(..)`.
pub fn select_box(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    current: impl Into<SharedString>,
    t: &Theme,
) -> Button {
    crate::button(id.into())
        .outline()
        .accessibility_label(label)
        .flex_none()
        .min_w(px(144.))
        .max_w(px(240.))
        .px_2p5()
        .child(
            div()
                .size_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .text_color(t.text)
                .child(div().min_w_0().truncate().child(current.into()))
                .child(icon(IconName::CaretDown, 12.)),
        )
}
