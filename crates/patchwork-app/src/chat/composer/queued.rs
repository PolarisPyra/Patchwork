//! The messages waiting for the running turn, listed right above the composer's text.
//!
//! Each message can be edited in place, steer the running turn, or be dropped. With no turn
//! running the list also sends them on.

use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::input::{InputEvent, Textarea, TextareaState};
use gpui::component::scroll::ScrollableElement as _;
use gpui::{
    AnyElement, Entity, Focusable as _, KeyDownEvent, Role, SharedString, Subscription, Window,
    div, prelude::*, px, rems,
};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_sm, fs_xs, radius};

use super::draft::Composer;
use crate::chat::host::ChatEvent;

/// The list's greatest height; more messages than fit scroll inside it.
const LIST_MAX_H: f32 = 160.;
/// A row's height, and the side of its icon buttons.
const ROW_H: f32 = 28.;
const LINE_H: f32 = 1.25;

/// A queued message, as the list shows it.
#[derive(Debug)]
pub(super) struct Queued {
    pub id: String,
    pub text: String,
}

pub(super) struct QueueEdit {
    id: String,
    field: Entity<TextareaState>,
    _enter: Subscription,
    _hold: patchwork_client::local::core::orchestration::QueueHold,
}

impl Composer {
    pub(super) fn queued_list(
        &mut self,
        queued: &[Queued],
        working: bool,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self
            .queue_edit
            .as_ref()
            .is_some_and(|edit| !queued.iter().any(|m| m.id == edit.id))
        {
            self.queue_edit = None;
        }
        let editing = self
            .queue_edit
            .as_ref()
            .map(|edit| (edit.id.clone(), edit.field.clone()));
        (!queued.is_empty())
            .then(|| queued_body(queued, working, editing.as_ref(), t, cx).into_any_element())
    }

    fn edit_queued(&mut self, id: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.host.chat(cx) else {
            return;
        };
        let Some(hold) = patchwork_client::AppState::get(cx)
            .core()
            .begin_queue_edit(&chat.id, id)
        else {
            return;
        };
        let field = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .default_value(text.to_string())
        });
        let enter = cx.subscribe_in(&field, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = event {
                this.save_queued_edit(window, cx);
            }
        });
        window.focus(&field.read(cx).focus_handle(cx), cx);
        self.queue_edit = Some(QueueEdit {
            id: id.to_string(),
            field,
            _enter: enter,
            _hold: hold,
        });
        cx.notify();
    }

    /// Alt+Up in an empty composer edits the latest queued message.
    pub(super) fn edit_latest_queued(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.editor.read(cx).content.trim().is_empty() || !self.attachments.is_empty() {
            return false;
        }
        let Some((id, text)) = self.host.chat(cx).and_then(|chat| {
            chat.messages
                .iter()
                .rfind(|m| m.queued)
                .map(|m| (m.id.clone(), m.text.clone()))
        }) else {
            return false;
        };
        self.edit_queued(&id, &text, window, cx);
        true
    }

    fn save_queued_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.queue_edit else {
            return;
        };
        let text = edit.field.read(cx).value().trim().to_string();
        let Some(chat) = self.host.chat(cx) else {
            return;
        };
        let Some(message) = chat.messages.iter().find(|m| m.queued && m.id == edit.id) else {
            return;
        };
        if text.is_empty() && message.attachments.is_empty() {
            return;
        }
        if let Err(error) = patchwork_client::AppState::get(cx).core().edit_queued(
            &chat.id,
            &edit.id,
            text,
            message.attachments.clone(),
        ) {
            patchwork_client::AppState::set_error(cx, Some(error.to_string()));
            return;
        }
        self.queue_edit = None;
        cx.emit(ChatEvent::Reload);
        self.back_to_draft(window, cx);
    }

    fn cancel_queued_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.queue_edit.take().is_some() {
            self.back_to_draft(window, cx);
        }
    }

    fn back_to_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.editor.focus_handle(cx), cx);
        cx.notify();
    }
}

fn queued_body(
    queued: &[Queued],
    working: bool,
    editing: Option<&(String, Entity<TextareaState>)>,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> impl IntoElement + use<> {
    let rows: Vec<AnyElement> = queued
        .iter()
        .map(|m| match editing.filter(|(id, _)| *id == m.id) {
            Some((_, field)) => editing_row(m, field, t, cx),
            None => queued_row(m, working, t, cx),
        })
        .collect();
    let send = (!working && editing.is_none()).then(|| {
        div().flex().justify_end().child(
            patchwork_ui::button("queue-send")
                .ghost()
                .xsmall()
                .label("Send")
                .accessibility_label("Send the queued messages")
                .on_click(cx.listener(|_, _, _, cx| {
                    cx.emit(ChatEvent::SendQueued);
                })),
        )
    });
    div()
        .id("queued-list")
        .flex()
        .flex_col()
        .gap_1()
        .px_1()
        .pb_1()
        .max_h(px(LIST_MAX_H))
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
        .children(send)
}

fn icon_button(
    kind: &str,
    id: &str,
    label: &'static str,
    name: IconName,
    t: &Theme,
) -> gpui::component::button::Button {
    patchwork_ui::button(SharedString::from(format!("queue-{kind}-{id}")))
        .ghost()
        .small()
        .size(px(ROW_H))
        .p_0()
        .flex_none()
        .accessibility_label(label)
        .tooltip(label)
        .text_color(t.text_muted)
        .child(icon(name, 14.))
}

fn row(id: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(format!("queued-{id}")))
        .role(Role::ListItem)
        .flex()
        .min_w_0()
        .min_h(px(ROW_H))
        .items_center()
        .gap_1()
        .px_1()
        .rounded(px(radius()))
}

fn editing_row(
    m: &Queued,
    field: &Entity<TextareaState>,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> AnyElement {
    let save = icon_button("save", &m.id, "Save queued message", IconName::Check, t)
        .on_click(cx.listener(|this, _, window, cx| this.save_queued_edit(window, cx)));
    let cancel = icon_button("cancel", &m.id, "Cancel edit", IconName::X, t)
        .on_click(cx.listener(|this, _, window, cx| this.cancel_queued_edit(window, cx)));
    row(&m.id)
        .bg(t.bg_editor)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .capture_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        this.cancel_queued_edit(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(
                    Textarea::new(field)
                        .appearance(false)
                        .text_size(px(fs_sm()))
                        .line_height(rems(LINE_H))
                        .aria_label("Edit queued message"),
                ),
        )
        .child(save)
        .child(cancel)
        .into_any_element()
}

/// One queued message: its text, and the buttons to steer with it, edit it, or take it back.
fn queued_row(m: &Queued, working: bool, t: &Theme, cx: &mut Context<Composer>) -> AnyElement {
    let text = if m.text.trim().is_empty() {
        "Attachments only".to_string()
    } else {
        m.text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let edit = {
        let (id, text) = (m.id.clone(), m.text.clone());
        icon_button(
            "edit",
            &m.id,
            "Edit queued message",
            IconName::PencilSimple,
            t,
        )
        .on_click(cx.listener(move |this, _, window, cx| this.edit_queued(&id, &text, window, cx)))
    };
    let steer = {
        let id = m.id.clone();
        patchwork_ui::button(SharedString::from(format!("queue-steer-{}", m.id)))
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
        icon_button("remove", &m.id, "Move back to draft", IconName::X, t).on_click(cx.listener(
            move |_, _, _, cx| {
                cx.emit(ChatEvent::RemoveQueued(id.clone()));
            },
        ))
    };
    row(&m.id)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_height(rems(LINE_H))
                .truncate()
                .child(text),
        )
        .child(steer)
        .child(edit)
        .child(remove)
        .into_any_element()
}
