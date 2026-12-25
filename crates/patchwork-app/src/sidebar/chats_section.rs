use std::sync::Arc;

use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use gpui::{AnyElement, FontWeight, Role, div, prelude::*, px};
use patchwork_ui::icons::IconName;
use patchwork_ui::theme;
use patchwork_ui::chat::chat_drag::ChatDrag;
use patchwork_domain::chats::Chat;

use crate::sidebar::chat_row::{TREE_SECTION_H, chat_row};
use crate::sidebar::frame::empty_row;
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
    let heading = div()
        .id("chats-section-heading")
        .role(Role::TreeItem)
        .aria_level(1)
        .aria_label("Unassigned chats")
        .aria_expanded(open)
        .flex_none()
        .mr(px(-patchwork_ui::roomy(4.)))
        .flex()
        .items_center()
        .justify_between()
        .mt(px(if first { 4. } else { 10. }))
        .h(px(patchwork_ui::roomy(TREE_SECTION_H)))
        .mb_0p5()
        .pl_0p5()
        .pr_2()
        .text_size(px(patchwork_ui::fs_sm()))
        .font_weight(FontWeight::BOLD)
        .text_color(t.text_subtle)
        .cursor_pointer()
        .hover(move |s| s.text_color(t.text))
        .on_click(cx.listener(|this, _, _, cx| {
            this.toggle_collapsed(CHATS_SECTION, cx);
        }))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(
                    patchwork_ui::button("toggle-chats-section")
                        .ghost()
                        .small()
                        .w_4()
                        .h_5()
                        .p_0()
                        .flex_none()
                        .icon(if open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretRight
                        })
                        .accessibility_label(if open {
                            "Collapse unassigned chats"
                        } else {
                            "Expand unassigned chats"
                        })
                        .aria_expanded(open)
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_collapsed(CHATS_SECTION, cx);
                        })),
                )
                .child(div().min_w_0().truncate().child("UNASSIGNED CHATS")),
        )
        .child(new_chat);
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
