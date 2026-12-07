// Rust guideline compliant 2026-11-29

use gpui::component::button::ButtonVariants as _;
use gpui::{AnyElement, div, prelude::*, px};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::theme;
use patchwork_model::chats::Chat;

use crate::chat_row::chat_row;
use crate::frame::{empty_row, section_label};
use crate::{Row, Sidebar};

pub(crate) fn chats_section(
    w: &Sidebar,
    chats: &[&Chat],
    first: bool,
    rows: &mut Vec<Row>,
    selected: Option<&str>,
    cx: &mut Context<Sidebar>,
) -> Vec<AnyElement> {
    let t = *theme(cx);
    let new_chat = patchwork_design_theme::button("new-single-chat")
        .ghost()
        .size_6()
        .p_0()
        .flex_none()
        .text_color(t.text_muted)
        .child(icon(IconName::Plus, 17.))
        .tooltip("New chat")
        .accessibility_label("New chat")
        .on_click(cx.listener(|this, _, _, cx| this.new_chat_in(None, None, cx)))
        .into_any_element();
    let mut out = vec![section_label("Chats", first, Some(new_chat), &t).into_any_element()];
    if chats.is_empty() {
        out.push(empty_row("No chats yet", &t).into_any_element());
        return out;
    }
    let mut list = div().flex_none().mx(px(-8.));
    for th in chats {
        rows.push(Row::Chat(th.id.clone()));
        list = list.child(chat_row(w, th, 0, selected, cx));
    }
    out.push(list.into_any_element());
    out
}
