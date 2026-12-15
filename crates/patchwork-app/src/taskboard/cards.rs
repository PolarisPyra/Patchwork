use gpui::component::Sizable as _;
use gpui::{AnyElement, Hsla, div, prelude::*};
use patchwork_domain::chats::Standing;
use patchwork_ui::icons::{IconName, Spinner, icon};

use super::layout::{alarm, ink, warm};

/// How a chat stands, in words.
pub(super) fn word(standing: Standing) -> &'static str {
    match standing {
        Standing::Working => "working",
        Standing::Waiting => "waiting on you",
        Standing::Done => "done",
        Standing::Failed => "failed",
    }
}

/// How a chat stands, as a mark at the start of its row.
pub(super) fn mark(standing: Standing) -> AnyElement {
    let glyph = |name: IconName, color: Hsla| {
        div()
            .flex_none()
            .text_color(color)
            .child(icon(name, 14.))
            .into_any_element()
    };
    match standing {
        Standing::Working => Spinner::new()
            .with_size(gpui::px(14.))
            .color(ink(0.8))
            .into_any_element(),
        Standing::Waiting => glyph(IconName::CircleFill, warm()),
        Standing::Done => glyph(IconName::Check, ink(0.5)),
        Standing::Failed => glyph(IconName::Warning, alarm()),
    }
}
