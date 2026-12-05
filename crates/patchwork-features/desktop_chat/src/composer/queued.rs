//! The workspace row's button for the messages waiting for the running turn, and the popover
//! that lists them.
//!
//! Each message can be taken back to edit, steer the running turn, or be dropped. With no turn
//! running the popover also sends them on.

use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::button::{ButtonCustomVariant, ButtonVariants as _};
use gpui::component::popover::Popover;
use gpui::component::scroll::ScrollableElement as _;
use gpui::{Anchor, AnyElement, Role, SharedString, div, prelude::*, px};
use patchwork_design_theme::icons::{IconName, icon};
use patchwork_design_theme::{Theme, fs_sm, fs_xs, radius};

use super::draft::Composer;
use crate::host::ChatEvent;

/// The popover's width.
const POPOVER_W: f32 = 420.;
/// The popover's greatest height; more messages than fit scroll inside it.
const POPOVER_MAX_H: f32 = 360.;
/// The space between the button and the popover above it.
const GAP: f32 = 8.;
/// A row's height, and the side of its icon buttons.
const ROW_H: f32 = 28.;

/// A queued message, as the popover lists it.
#[derive(Debug)]
pub(super) struct Queued {
    pub id: String,
    pub text: String,
}

fn count_label(count: usize) -> String {
    if count == 1 {
        "1 queued message".to_string()
    } else {
        format!("{count} queued messages")
    }
}

impl Composer {
    pub(super) fn queued_chip(
        &mut self,
        queued: &[Queued],
        working: bool,
        editing: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if queued.is_empty() {
            self.queue_open = false;
            return None;
        }
        let open = self.queue_open;
        let label = count_label(queued.len());
        let button = patchwork_design_theme::button("queued")
            .custom(ButtonCustomVariant::new(cx).foreground(t.text))
            .accessibility_label(label.clone())
            .tooltip(label)
            .h_5()
            .px_0()
            .text_color(if open { t.text } else { t.text_muted })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .line_height(px(16.))
                    .child(icon(IconName::ListBullets, 13.).flex_none())
                    .child(queued.len().to_string()),
            );
        let body = open.then(|| queued_body(queued, working, editing, t, cx));
        let composer = cx.entity().downgrade();
        Some(
            Popover::new("queued-popover")
                .anchor(Anchor::BottomRight)
                .offset(px(GAP))
                .open(open)
                .on_open_change(move |&open, _, cx| {
                    _ = composer.update(cx, |c, cx| {
                        c.queue_open = open;
                        cx.notify();
                    });
                })
                .trigger(button)
                .w(px(POPOVER_W))
                .p_0()
                .overflow_hidden()
                .text_color(t.text)
                .children(body)
                .into_any_element(),
        )
    }
}

fn queued_body(
    queued: &[Queued],
    working: bool,
    editing: bool,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> impl IntoElement + use<> {
    let rows: Vec<AnyElement> = queued
        .iter()
        .map(|m| queued_row(m, working, editing, t, cx))
        .collect();
    let actions = (editing || !working).then(|| {
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .when(editing, |d| {
                d.child(
                    patchwork_design_theme::button("queue-cancel-edit")
                        .ghost()
                        .xsmall()
                        .label("Cancel edit")
                        .text_color(t.text_muted)
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ChatEvent::CancelQueuedEdit);
                        })),
                )
            })
            .when(!working, |d| {
                d.child(
                    patchwork_design_theme::button("queue-send")
                        .ghost()
                        .xsmall()
                        .label("Send")
                        .accessibility_label("Send the queued messages")
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(ChatEvent::SendQueued);
                        })),
                )
            })
    });
    div()
        .id("queued-list")
        .flex()
        .flex_col()
        .gap_1()
        .p_2()
        .max_h(px(POPOVER_MAX_H))
        .overflow_y_scrollbar()
        .text_size(px(fs_sm()))
        .child(
            div()
                .id("queued-rows")
                .role(Role::List)
                .aria_label("Queued messages")
                .flex()
                .flex_col()
                .gap_1()
                .children(rows),
        )
        .children(actions)
}

/// One queued message: its text, and the buttons to edit it, steer with it, or take it back.
fn queued_row(
    m: &Queued,
    working: bool,
    editing: bool,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> AnyElement {
    let text = if m.text.trim().is_empty() {
        "Attachments only".to_string()
    } else {
        m.text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let icon_button = |kind: &str, label: &'static str, name: IconName| {
        patchwork_design_theme::button(SharedString::from(format!("queue-{kind}-{}", m.id)))
            .ghost()
            .small()
            .size(px(ROW_H))
            .p_0()
            .flex_none()
            .accessibility_label(label)
            .tooltip(label)
            .text_color(t.text_muted)
            .child(icon(name, 14.))
    };
    let edit = {
        let id = m.id.clone();
        icon_button("edit", "Edit queued message", IconName::PencilSimple)
            .disabled(editing)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.queue_open = false;
                cx.emit(ChatEvent::EditQueued(id.clone()));
                cx.notify();
            }))
    };
    let steer = {
        let id = m.id.clone();
        patchwork_design_theme::button(SharedString::from(format!("queue-steer-{}", m.id)))
            .ghost()
            .small()
            .h(px(ROW_H))
            .px_2()
            .accessibility_label("Steer the reply with this message")
            .flex_none()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .child(icon(IconName::ArrowRight, 12.).flex_none())
                    .child("Steer"),
            )
            .disabled(!working)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ChatEvent::SteerQueued(id.clone()));
            }))
    };
    let remove = {
        let id = m.id.clone();
        icon_button("remove", "Remove queued message", IconName::X).on_click(cx.listener(
            move |_, _, _, cx| {
                cx.emit(ChatEvent::RemoveQueued(id.clone()));
            },
        ))
    };
    div()
        .id(SharedString::from(format!("queued-{}", m.id)))
        .role(Role::ListItem)
        .flex()
        .min_w_0()
        .min_h(px(ROW_H))
        .items_center()
        .gap_1()
        .px_1()
        .rounded(px(radius()))
        .child(div().flex_1().min_w_0().truncate().child(text))
        .child(steer)
        .child(edit)
        .child(remove)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::count_label;

    #[test]
    fn the_button_names_how_many_messages_wait() {
        assert_eq!(count_label(1), "1 queued message");
        assert_eq!(count_label(3), "3 queued messages");
    }
}
