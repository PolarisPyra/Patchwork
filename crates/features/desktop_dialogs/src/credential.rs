//! Git's sign-in questions: a dialog over the window that takes a user name, a password drawn as
//! dots, or a yes or no, and hands the answer to the git command waiting on it. Escape declines.

// Rust guideline compliant 2026-11-28

use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use gpui::component::WindowExt as _;
use std::collections::VecDeque;

use gpui::{Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window, div, prelude::*, px};
use patchwork_client::local::core::source_control::{CredentialKind, CredentialRequest};

use gpui::component::input::{Input, InputEvent, InputState};
use patchwork_design_theme::{font_mono, fs_md, theme};

/// How wide the dialog is.
const WIDTH: f32 = 420.;

/// The question shown, with the field its answer is typed in.
struct Asked {
    request: CredentialRequest,
    field: Entity<InputState>,
    focus: FocusHandle,
    /// Enter and changes in the field.
    _typed: Subscription,
}

/// The last question was answered, so the window takes the focus back.
#[derive(Debug, Clone, Copy)]
pub struct Answered;

/// The question shown now, and those that arrived while it was.
#[derive(Default)]
pub struct CredentialDialog {
    asked: Option<Asked>,
    waiting: VecDeque<CredentialRequest>,
    /// Whether the kit dialog that shows the questions is open.
    shown: bool,
}

impl std::fmt::Debug for CredentialDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialDialog")
            .field("open", &self.asked.is_some())
            .field("waiting", &self.waiting.len())
            .field("shown", &self.shown)
            .finish()
    }
}

impl EventEmitter<Answered> for CredentialDialog {}

impl CredentialDialog {
    /// Whether a question is shown.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.asked.is_some()
    }

    /// Shows `request`, after the questions already waiting.
    pub fn ask(&mut self, request: CredentialRequest, window: &mut Window, cx: &mut Context<Self>) {
        if self.asked.is_some() {
            return self.waiting.push_back(request);
        }
        let secret = request.kind == CredentialKind::Secret;
        let field = cx.new(|cx| InputState::new(window, cx).masked(secret));
        let typed =
            cx.subscribe_in(
                &field,
                window,
                |this, field, e: &InputEvent, window, cx| match e {
                    InputEvent::PressEnter { .. } => {
                        let value = field.read(cx).value().to_string();
                        this.answer(Some(value), window, cx);
                    }
                    InputEvent::Change => cx.notify(),
                    InputEvent::Focus | InputEvent::Blur => {}
                },
            );
        if !self.shown {
            self.shown = true;
            let this = cx.entity();
            window.open_dialog(cx, move |dialog, _, cx| {
                let confirm = this
                    .read(cx)
                    .asked
                    .as_ref()
                    .is_some_and(|a| a.request.kind == CredentialKind::Confirm);
                let closed = this.clone();
                dialog
                    .title(if confirm {
                        "Trust this host?"
                    } else {
                        "Sign in"
                    })
                    .w(px(WIDTH))
                    .child(this.clone())
                    // Escape, the close button and a press outside decline.
                    .on_close(move |_, window, cx| {
                        closed.update(cx, |this, cx| {
                            this.shown = false;
                            this.answer(None, window, cx);
                        });
                    })
            });
        }
        let focus = cx.focus_handle();
        if request.kind == CredentialKind::Confirm {
            window.focus(&focus, cx);
        } else {
            window.focus(&field.focus_handle(cx), cx);
        }
        self.asked = Some(Asked {
            request,
            field,
            focus,
            _typed: typed,
        });
        cx.notify();
    }

    /// Hands `value` to the command that asked, or with None declines, then shows the next
    /// question.
    fn answer(&mut self, value: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        // The field is dropped with what was typed in it.
        asked
            .field
            .update(cx, |field, cx| field.set_value("", window, cx));
        asked.request.answer(value);
        if let Some(next) = self.waiting.pop_front() {
            self.ask(next, window, cx);
        } else {
            if std::mem::take(&mut self.shown) {
                window.close_dialog(cx);
            }
            cx.emit(Answered);
        }
        cx.notify();
    }
}

impl Render for CredentialDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(asked) = self.asked.as_ref() else {
            return div().into_any_element();
        };
        let t = *theme(cx);
        let confirm = asked.request.kind == CredentialKind::Confirm;
        let (no, yes) = if confirm {
            ("No", "Yes")
        } else {
            ("Cancel", "Continue")
        };
        let field = asked.field.clone();
        let decline = patchwork_design_theme::button("credential-decline")
            .small()
            .label(no)
            .on_click(cx.listener(|this, _, window, cx| {
                // ssh takes the word, where git takes no answer as a refusal.
                let said = this
                    .asked
                    .as_ref()
                    .filter(|a| a.request.kind == CredentialKind::Confirm)
                    .map(|_| "no".to_string());
                this.answer(said, window, cx);
            }));
        let accept = patchwork_design_theme::button("credential-accept")
            .primary()
            .small()
            .label(yes)
            .on_click(cx.listener(move |this, _, window, cx| {
                let value = if confirm {
                    "yes".to_string()
                } else {
                    field.read(cx).value().to_string()
                };
                this.answer(Some(value), window, cx);
            }));
        div()
            .track_focus(&asked.focus)
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(fs_md()))
            .child(
                // The host and fingerprint to check, so primary text.
                div().text_color(t.text).child(asked.request.prompt.clone()),
            )
            .when(!confirm, |card| {
                card.child(
                    Input::new(&asked.field)
                        .font_family(font_mono())
                        .aria_label(asked.request.prompt.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(decline)
                    .child(accept),
            )
            .into_any_element()
    }
}
