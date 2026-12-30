use std::sync::Arc;

use quilt::button::ButtonVariants as _;
use gpui::{AnyElement, div, prelude::*, px};
use patchwork_ui::icons::IconName;
use patchwork_ui::theme;
use patchwork_ui::chat::chat_drag::ChatDrag;
use patchwork_domain::chats::Chat;

use crate::sidebar::chat_row::chat_row;
use crate::sidebar::frame::{empty_row, section_heading};
use crate::sidebar::{Row, Sidebar};

pub(crate) const CHATS_SECTION: &str = "section:chats";

pub(crate) fn chats_section(
    w: &Sidebar,
    chats: &[&Arc<Chat>],
    first: bool,
    rows: &mut Vec<Row>,
    selected: Option<&str>,
    attention_only: bool,
    cx: &mut Context<Sidebar>,
) -> Vec<AnyElement> {
    let t = *theme(cx);
    let open = !w.collapsed.contains(CHATS_SECTION);
    let new_chat = patchwork_ui::button("new-single-chat")
        .ghost()
        .flex_none()
        .size_6()
        .p_0()
        .icon(IconName::Plus)
        .accessibility_label("New chat")
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.new_chat_in(None, None, cx);
        }))
        .into_any_element();
    let heading = section_heading(
        "chats-section-heading",
        "toggle-chats-section",
        CHATS_SECTION,
        "unassigned chats",
        "UNASSIGNED CHATS",
        open,
        first,
        new_chat,
        &t,
        cx,
    );
    let heading = heading
        .drag_over::<ChatDrag>(move |s, _, _, _| s.bg(t.bg_hover))
        .on_drop(cx.listener(|this, drag: &ChatDrag, _, cx| {
            this.drop_task_in_unassigned(&drag.chat, cx);
        }));
    let mut out = vec![heading.into_any_element()];
    if open && chats.is_empty() {
        out.push(
            empty_row(
                if attention_only {
                    "No chats need attention"
                } else {
                    "No unassigned chats yet"
                },
                &t,
            )
            .into_any_element(),
        );
        return out;
    }
    if open {
        let mut list = div().flex_none().mx(px(-8.));
        for th in chats {
            rows.push(Row::Chat(th.id.clone()));
            list = list.child(chat_row(w, th, 0, selected, cx));
        }
        out.push(list.into_any_element());
    }
    out
}
