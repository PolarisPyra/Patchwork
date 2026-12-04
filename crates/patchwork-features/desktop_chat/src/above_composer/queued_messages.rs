//! Messages sent while the agent was busy, waiting for its turn to end.
//!
//! The agent has not seen them
//! yet, so each can be taken back to edit or dropped, steer the running turn, or be sent on.
//! Also what is written and attached in the composer, kept apart for each chat.

// Rust guideline compliant 2026-11-29

use crate::prelude::*;
use patchwork_client::AppState;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::component::collapsible::Collapsible;
use gpui::component::scroll::ScrollableElement as _;
use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Div, FontWeight, Role, SharedString, Stateful,
    div, ease_out_quint, prelude::*, px,
};
use patchwork_client::local::core::chats::{Attachment, Message};

use super::goal_bar::strip_action;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{fs_sm, fs_xs, radius_sm, Theme};
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::component::{Disableable as _, Sizable as _};
use patchwork_design_theme::icons::icon;
use crate::window::{is_working};

const STRIP_ENTER: Duration = Duration::from_millis(200);
const ROW_ENTER: Duration = Duration::from_millis(180);

/// What is written and attached in the composer, unsent.
type Draft = (String, Vec<Attachment>);

/// A queued message being edited in the composer, and the draft the edit set aside.
pub struct QueuedEdit {
    chat: String,
    id: String,
    saved: Draft,
}

/// Each chat's draft while another chat is open, so the composer shows only the open chat's.
#[derive(Default)]
pub struct ChatDrafts {
    /// The chat the composer's draft belongs to: `None` is a chat not started yet.
    shown: Option<String>,
    kept: HashMap<Option<String>, Draft>,
}

/// The window's queued messages methods, for any [`ChatWindow`].
pub trait QueuedMessagesExt: ChatWindow {
    /// The open chat's queued messages, oldest first.
    fn queued(&self) -> Vec<&Message> {
        self.chat
            .as_ref()
            .map(|t| {
                t.messages
                    .iter()
                    .filter(|m| m.queued)
                    .map(Arc::as_ref)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn editing_queued(&self) -> bool {
        self.queued_edit.is_some()
    }

    /// The composer's draft. The composer's own handlers defer what leads here: it cannot be
    /// read or changed from inside one of them.
    fn composer_draft(&self, cx: &App) -> Draft {
        self.composer.read(cx).draft(cx)
    }

    fn set_composer_draft(&self, draft: Draft, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |c, cx| c.set_draft(&draft.0, draft.1, cx));
    }

    /// The composer shows the open chat's draft: opening another chat, or starting one, keeps
    /// what was written and attached for the chat left and brings back the other's. An edit of a
    /// queued message is dropped on the way, and the draft it set aside is the one kept.
    fn sync_chat_draft(&mut self, cx: &mut Context<Self>) {
        let open = |w: &Self| w.chat.as_ref().map(|t| t.id.clone());
        if self.chat_drafts.shown == open(self) {
            return;
        }
        // Deferred: the composer is not changed while the chat is drawn.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                let now = open(this);
                if this.chat_drafts.shown == now {
                    return;
                }
                let left = match this.queued_edit.take() {
                    Some(edit) => edit.saved,
                    None => this.composer_draft(cx),
                };
                let was = std::mem::replace(&mut this.chat_drafts.shown, now.clone());
                if !left.0.trim().is_empty() || !left.1.is_empty() {
                    this.chat_drafts.kept.insert(was, left);
                }
                let draft = this.chat_drafts.kept.remove(&now).unwrap_or_default();
                this.set_composer_draft(draft, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Editing puts a queued message's text and attachments in the composer, setting the draft
    /// aside.
    fn edit_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = &self.chat else {
            return;
        };
        let Some(message) = chat.messages.iter().find(|m| m.queued && m.id == id) else {
            return;
        };
        let draft = (message.text.clone(), message.attachments.clone());
        self.queued_edit = Some(QueuedEdit {
            chat: chat.id.clone(),
            id: id.to_string(),
            saved: self.composer_draft(cx),
        });
        self.set_composer_draft(draft, cx);
        cx.notify();
    }

    /// Alt+Up in an empty composer edits the latest queued message.
    fn edit_latest_queued(&mut self, cx: &mut Context<Self>) {
        let (text, attachments) = self.composer_draft(cx);
        if self.queued_edit.is_some() || !text.trim().is_empty() || !attachments.is_empty() {
            return;
        }
        if let Some(id) = self.queued().last().map(|m| m.id.clone()) {
            self.edit_queued(&id, cx);
        }
    }

    /// Puts back the draft the edit set aside.
    fn cancel_queued_edit(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.queued_edit.take() {
            self.set_composer_draft(edit.saved, cx);
            cx.notify();
        }
    }

    /// Saves what the composer holds as the edited queued message: its text, and its attachments
    /// as they now are. The draft the edit set aside comes back.
    fn update_queued(&mut self, cx: &mut Context<Self>) {
        let (text, attachments) = self.composer_draft(cx);
        let text = text.trim().to_string();
        if text.is_empty() && attachments.is_empty() {
            return;
        }
        let Some(edit) = self.queued_edit.take() else {
            return;
        };
        match self
            .core
            .edit_queued(&edit.chat, &edit.id, text, attachments)
        {
            Ok(()) => self.set_composer_draft(edit.saved, cx),
            Err(e) => {
                AppState::set_error(cx, Some(e.to_string()));
                self.queued_edit = Some(edit);
            }
        }
        self.reload(cx);
    }

    /// Takes a queued message back from the agent's queue.
    fn remove_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        let id = id.to_string();
        self.change(
            "take the queued message back",
            move |core| core.remove_queued(&chat, &id),
            cx,
        );
    }

    fn steer_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| is_working(t)) else {
            return;
        };
        let (core, chat, id) = (Arc::clone(&self.core), chat.id.clone(), id.to_string());
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.chats().steer(&chat, &id),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }

    /// Ctrl+Enter in the composer steers with the first queued message, showing the Steer button
    /// pressed for a moment, as a click would.
    fn steer_first_queued(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.queued().first().map(|m| m.id.clone()) else {
            return;
        };
        self.steer_pressed = true;
        // Long enough for the pressed look to be seen.
        patchwork_design_theme::tasks::after(cx, Duration::from_millis(150), |this, cx| {
            this.steer_pressed = false;
            cx.notify();
        });
        self.steer_queued(&id, cx);
    }

    /// Sends the queue on once no turn runs.
    fn resume_queued(&mut self, cx: &mut Context<Self>) {
        let Some(chat) = self.chat.as_ref().filter(|t| !is_working(t)) else {
            return;
        };
        let (core, chat) = (Arc::clone(&self.core), chat.id.clone());
        patchwork_design_theme::tasks::off_thread(
            cx,
            move || core.resume_queued(&chat),
            move |this, result, cx| {
                if let Err(e) = result {
                    AppState::set_error(cx, Some(e.to_string()));
                }
                this.reload(cx);
            },
        );
    }

    /// A queued message can be sent while it is being edited: the agent took it, or it was
    /// steered. What was typed and attached stays in the composer as an ordinary draft, after the
    /// draft the edit had set aside. Leaving the chat drops the edit, as `sync_chat_draft` does.
    fn settle_queued_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &self.queued_edit else {
            return;
        };
        let open = self.chat.as_ref().map(|t| t.id.as_str());
        if open != Some(edit.chat.as_str()) || self.queued().iter().any(|m| m.id == edit.id) {
            return;
        }
        // Deferred: the composer is not changed while the chat is drawn.
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |this, cx| {
                let ui: &mut crate::ChatUi = this;
                let open = ui.chat.as_ref().map(|t| t.id.as_str());
                let Some(edit) = ui
                    .queued_edit
                    .take_if(|edit| open == Some(edit.chat.as_str()))
                else {
                    return;
                };
                let (typed, attached) = this.composer_draft(cx);
                let (mut text, mut attachments) = edit.saved;
                if text.trim().is_empty() {
                    text = typed;
                } else {
                    text = format!("{text}\n\n{typed}");
                }
                for attachment in attached {
                    if !attachments.iter().any(|a| a.path == attachment.path) {
                        attachments.push(attachment);
                    }
                }
                this.set_composer_draft((text, attachments), cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl<W: ChatWindow> QueuedMessagesExt for W {}

fn icon_action(
    id: String,
    label: &'static str,
    name: IconName,
    enabled: bool,
    t: &Theme,
    cx: &App,
) -> Button {
    // Faint at rest; the hover fill and full text on hover.
    let look = ButtonCustomVariant::new(cx)
        .foreground(t.text)
        .hover(t.bg_hover)
        .active(t.bg_hover);
    patchwork_design_theme::button(SharedString::from(id))
        .custom(look)
        .accessibility_label(label)
        .disabled(!enabled)
        .tooltip(label)
        .when(!enabled, |b| b.opacity(0.4))
        .flex_none()
        .size_6()
        .px_0()
        .rounded(px(radius_sm()))
        .text_color(t.text_subtle)
        .child(icon(name, 13.))
}

/// One queued message: its text, and the buttons to edit it, steer with it, or take it back.
/// `first` is the one Ctrl+Enter steers with, which shows its Steer button pressed.
fn queued_row<W: ChatWindow>(
    w: &W,
    m: &Message,
    first: bool,
    working: bool,
    t: &Theme,
    cx: &mut Context<W>,
) -> AnyElement {
    let hover = t.bg_hover;
    let text = if m.text.is_empty() {
        "Attachments only".to_string()
    } else {
        m.text.clone()
    };
    let editing = w.queued_edit.as_ref().map(|e| e.id.as_str());
    let edit = icon_action(
        format!("queue-edit-{}", m.id),
        "Edit queued message",
        IconName::PencilSimple,
        editing.is_none(),
        t,
        cx,
    );
    let edit = {
        let id = m.id.clone();
        edit.on_click(cx.listener(move |w, _, _, cx| w.edit_queued(&id, cx)))
    };
    // Borderless at rest, unless it is the one Ctrl+Enter is pressing; the border and the hover
    // fill on hover.
    let look = ButtonCustomVariant::new(cx)
        .color(t.border)
        .foreground(t.accent_text)
        .hover(hover)
        .active(hover);
    let pressed = first && w.steer_pressed;
    let steer = patchwork_design_theme::button(SharedString::from(format!("queue-steer-{}", m.id)))
        .custom(look)
        .small()
        .accessibility_label("Steer queued message")
        .disabled(!working)
        .flex_none()
        .h_6()
        .px_1p5()
        .rounded(px(radius_sm()))
        .border_1()
        .text_color(t.accent_text)
        .map(|b| {
            if pressed {
                b.border_color(t.border).bg(hover)
            } else {
                b.border_color(gpui::transparent_black())
                    .bg(gpui::transparent_black())
            }
        })
        .when(!working, |b| b.opacity(0.4).text_color(t.text_subtle))
        .child(icon(IconName::ArrowRight, 13.))
        .child(div().text_size(px(fs_xs())).child("Steer"));
    let steer = {
        let id = m.id.clone();
        steer.on_click(cx.listener(move |w, _, _, cx| w.steer_queued(&id, cx)))
    };
    let id = m.id.clone();
    let remove = icon_action(
        format!("queue-remove-{}", m.id),
        "Remove queued message",
        IconName::X,
        true,
        t,
        cx,
    )
    .on_click(cx.listener(move |w, _, _, cx| w.remove_queued(&id, cx)));
    div()
        .id(SharedString::from(format!("queued-{}", m.id)))
        .role(Role::ListItem)
        .relative()
        .flex()
        .min_w_0()
        // A tall message keeps its buttons at the top right, beside its first line.
        .items_start()
        .gap_2()
        .border_t_1()
        .border_color(t.border)
        .px_2p5()
        .py_1p5()
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .min_h_6()
                .items_center()
                .child(
                    div()
                        .id(SharedString::from(format!("queued-text-{}", m.id)))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text)
                        .child(text),
                ),
        )
        .child(edit)
        .child(steer)
        .child(remove)
        .with_animation(
            SharedString::from(format!("queued-row-in-{}", m.id)),
            Animation::new(ROW_ENTER).with_easing(ease_out_quint()),
            |el, d| el.opacity(d).top(px(6. * (1. - d))),
        )
        .into_any_element()
}

/// The queued strip, over the composer, while the chat has queued messages: a row for each,
/// oldest first, which is the order they are sent in.
pub fn queued_strip<W: ChatWindow>(
    w: &mut W,
    t: &Theme,
    cx: &mut Context<W>,
) -> Option<Stateful<Div>> {
    w.settle_queued_edit(cx);
    let chat = w.chat.as_ref()?;
    let queued = w.queued();
    if queued.is_empty() {
        return None;
    }
    let working = is_working(chat);
    let open = w.queue_open;
    let editing = w.queued_edit.is_some();
    let (muted, fg) = (t.text_muted, t.text);
    let title = if queued.len() == 1 {
        "Queued message".to_string()
    } else {
        format!("{} queued messages", queued.len())
    };
    let rows: Vec<AnyElement> = queued
        .iter()
        .enumerate()
        .map(|(i, m)| queued_row(w, m, i == 0, working, t, cx))
        .collect();
    let toggle = patchwork_design_theme::button("queue-toggle")
        .custom(ButtonCustomVariant::new(cx).foreground(fg))
        .accessibility_label("Queued messages")
        .aria_expanded(open)
        .flex_1()
        .min_w_0()
        .h_auto()
        .px_0()
        .text_color(muted)
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_sm()))
                .child(
                    icon(IconName::ListBullets, 13.)
                        .flex_none()
                        .text_color(t.text_subtle),
                )
                .child(
                    div()
                        .text_size(px(fs_xs()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    icon(
                        if open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretRight
                        },
                        12.,
                    )
                    .ml_auto()
                    .flex_none(),
                ),
        )
        .on_click(cx.listener(|w, _, _, cx| {
            w.queue_open = !w.queue_open;
            cx.notify();
        }));
    let actions = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .when(editing, |d| {
            d.child(
                strip_action("queue-cancel-edit", "Cancel edit", t)
                    .on_click(cx.listener(|w, _, _, cx| w.cancel_queued_edit(cx))),
            )
        })
        .when(!working, |d| {
            d.child(
                strip_action("queue-send", "Send", t)
                    .on_click(cx.listener(|w, _, _, cx| w.resume_queued(cx))),
            )
        });
    Some(
        div()
            .id("queued")
            .role(Role::Region)
            .aria_label("Queued messages")
            .mb_1p5()
            .child(
                div()
                    .relative()
                    .overflow_hidden()
                    .rounded(px(radius_sm()))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg_panel)
                    .text_size(px(fs_sm()))
                    .child(
                        Collapsible::new()
                            .open(open)
                            .child(
                                div()
                                    .flex()
                                    .h_9()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    // The strip's `overflow_hidden` clips to a rectangle, so the row
                                    // rounds its own corners to match the strip's: only the top two
                                    // while the queue is open under it.
                                    .map(|d| {
                                        if open {
                                            d.rounded_t(px(radius_sm()))
                                        } else {
                                            d.rounded(px(radius_sm()))
                                        }
                                    })
                                    .bg(t.bg_app)
                                    .px_2p5()
                                    .child(toggle)
                                    .child(actions),
                            )
                            .when(open, |c| {
                                c.content(
                                    div()
                                        .relative()
                                        .child(
                                            div()
                                                .id("queued-rows")
                                                .role(Role::List)
                                                .aria_label("Queued messages")
                                                // About four rows, then the list scrolls.
                                                .max_h(px(148.))
                                                .overflow_y_scroll()
                                                .track_scroll(&w.queue_scroll)
                                                .children(rows),
                                        )
                                        .vertical_scrollbar(&w.queue_scroll),
                                )
                            }),
                    )
                    .with_animation(
                        "queued-strip-in",
                        Animation::new(STRIP_ENTER).with_easing(ease_out_quint()),
                        |el, d| el.opacity(d).top(px(8. * (1. - d))),
                    ),
            ),
    )
}
