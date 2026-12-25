//! The messages waiting for the running turn, listed right above the composer's text.
//!
//! Each message can be edited in place, with its files, steer the running turn, or be dropped. With no turn
//! running the list also sends them on.

use quilt::Disableable as _;
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use patchwork_ui::editor::{InputEvent, Textarea, TextArea};
use quilt::ScrollableElement as _;
use gpui::{
    AnyElement, App, Entity, ExternalPaths, Focusable as _, KeyDownEvent, MouseButton, Role,
    SharedString, Subscription, Window, div, prelude::*, px, rems,
};
use patchwork_client::local::core::chats::Attachment;
use patchwork_ui::chat::attachment_chip;
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::{Theme, fs_sm, fs_xs, radius, tabular_figures};

use super::draft::Composer;
use super::send::AttachTo;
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
    /// How many files and folders it holds.
    pub files: usize,
}

pub(super) struct QueueEdit {
    id: String,
    field: Entity<TextArea>,
    attachments: Vec<Attachment>,
    _enter: Subscription,
    _hold: patchwork_client::local::core::orchestration::QueueHold,
}

impl Composer {
    pub(super) fn queued_list(
        &mut self,
        queued: &[Queued],
        working: bool,
        compacting: bool,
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
        (!queued.is_empty()).then(|| {
            queued_body(queued, working, compacting, self.queue_edit.as_ref(), t, cx)
                .into_any_element()
        })
    }

    /// Where pasted and dropped files go: the queued message being typed in, else the draft.
    pub(super) fn attach_target(&self, window: &Window, cx: &App) -> AttachTo {
        self.queue_edit
            .as_ref()
            .filter(|edit| edit.field.read(cx).focus_handle(cx).is_focused(window))
            .map_or(AttachTo::Draft, |edit| AttachTo::Queued(edit.id.clone()))
    }

    /// The files of the queued message `id`, while it is edited.
    pub(super) fn queued_attachments(&mut self, id: &str) -> Option<&mut Vec<Attachment>> {
        self.queue_edit
            .as_mut()
            .filter(|edit| edit.id == id)
            .map(|edit| &mut edit.attachments)
    }

    fn focus_queued_edit(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &self.queue_edit {
            window.focus(&edit.field.read(cx).focus_handle(cx), cx);
        }
    }

    fn edit_queued(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.host.chat(cx) else {
            return;
        };
        let Some(message) = chat.messages.iter().find(|m| m.queued && m.id == id) else {
            return;
        };
        let (text, attachments) = (message.text.clone(), message.attachments.clone());
        let Some(hold) = patchwork_client::AppState::get(cx)
            .core()
            .begin_queue_edit(&chat.id, id)
        else {
            return;
        };
        let field = cx.new(|cx| {
            TextArea::multi_line(cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .default_value(text)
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
            attachments,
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
        let Some(id) = self.host.chat(cx).and_then(|chat| {
            chat.messages
                .iter()
                .rfind(|m| m.queued)
                .map(|m| m.id.clone())
        }) else {
            return false;
        };
        self.edit_queued(&id, window, cx);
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
        if !chat.messages.iter().any(|m| m.queued && m.id == edit.id) {
            return;
        }
        if text.is_empty() && edit.attachments.is_empty() {
            return;
        }
        if let Err(error) = patchwork_client::AppState::get(cx).core().edit_queued(
            &chat.id,
            &edit.id,
            text,
            edit.attachments.clone(),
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
    compacting: bool,
    editing: Option<&QueueEdit>,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> impl IntoElement + use<> {
    let rows: Vec<AnyElement> = queued
        .iter()
        .map(|m| match editing.filter(|edit| edit.id == m.id) {
            Some(edit) => editing_row(edit, t, cx),
            // Nothing steers the agent while it compacts.
            None => queued_row(m, working && !compacting, t, cx),
        })
        .collect();
    let send = (!working && !compacting && editing.is_none()).then(|| {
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
) -> quilt::button::Button {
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

/// The files of the queued message being edited, each with a button to take it off.
fn edit_attachments(
    edit: &QueueEdit,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> Option<impl IntoElement + use<>> {
    let chips: Vec<_> = edit
        .attachments
        .iter()
        .map(|a| {
            let (id, path) = (edit.id.clone(), a.path.clone());
            attachment_chip(format!("queue-attachment-{}-{}", edit.id, a.path), a, t).child(
                patchwork_ui::button(SharedString::from(format!(
                    "queue-detach-{}-{}",
                    edit.id, a.path
                )))
                .text()
                .xsmall()
                .text_color(t.text_muted)
                .icon(IconName::X)
                .accessibility_label("Remove attachment")
                .on_click(cx.listener(move |this, _, window, cx| {
                    // The chip under the button opens the file on a click.
                    cx.stop_propagation();
                    if let Some(held) = this.queued_attachments(&id) {
                        held.retain(|a| a.path != path);
                    }
                    this.focus_queued_edit(window, cx);
                    cx.notify();
                })),
            )
        })
        .collect();
    (!chips.is_empty()).then(|| {
        div()
            .id("queue-attachments")
            .role(Role::List)
            .aria_label("Attachments")
            .flex()
            .flex_wrap()
            .gap_1p5()
            .pb_1()
            .children(chips)
    })
}

fn editing_row(edit: &QueueEdit, t: &Theme, cx: &mut Context<Composer>) -> AnyElement {
    let attach = [
        ("files", "Attach files", IconName::Paperclip, false),
        ("folder", "Attach folder", IconName::Folder, true),
    ]
    .map(|(kind, label, name, folders)| {
        let id = edit.id.clone();
        icon_button(kind, &edit.id, label, name, t).on_click(cx.listener(
            move |this, _, window, cx| {
                this.focus_queued_edit(window, cx);
                this.attach(AttachTo::Queued(id.clone()), folders, cx);
            },
        ))
    });
    let attachments = edit_attachments(edit, t, cx);
    let dropped_on = edit.id.clone();
    let save = icon_button("save", &edit.id, "Save queued message", IconName::Check, t)
        .on_click(cx.listener(|this, _, window, cx| this.save_queued_edit(window, cx)));
    let cancel = icon_button("cancel", &edit.id, "Cancel edit", IconName::X, t)
        .on_click(cx.listener(|this, _, window, cx| this.cancel_queued_edit(window, cx)));
    row(&edit.id)
        .bg(t.bg_editor)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                if window.default_prevented() {
                    return;
                }
                this.focus_queued_edit(window, cx);
                window.prevent_default();
            }),
        )
        .on_drop(cx.listener(move |this, files: &ExternalPaths, window, cx| {
            this.attach_paths_to(AttachTo::Queued(dropped_on.clone()), files.paths(), cx);
            this.focus_queued_edit(window, cx);
            cx.stop_propagation();
        }))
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
                    Textarea::new(&edit.field)
                        .appearance(false)
                        .text_size(px(fs_sm()))
                        .line_height(rems(LINE_H))
                        .aria_label("Edit queued message"),
                )
                .children(attachments),
        )
        .children(attach)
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
        let id = m.id.clone();
        icon_button(
            "edit",
            &m.id,
            "Edit queued message",
            IconName::PencilSimple,
            t,
        )
        .on_click(cx.listener(move |this, _, window, cx| this.edit_queued(&id, window, cx)))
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
    let files = (m.files > 0).then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .font_features(tabular_figures())
            .child(icon(IconName::Paperclip, 12.))
            .child(m.files.to_string())
    });
    row(&m.id)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_height(rems(LINE_H))
                .truncate()
                .child(text),
        )
        .children(files)
        .child(steer)
        .child(edit)
        .child(remove)
        .into_any_element()
}
