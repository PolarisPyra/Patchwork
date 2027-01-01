use std::fmt::Write as _;
use std::rc::Rc;
use std::time::Duration;

use gpui::App;
use loom_core::Element;
use patchwork_ui::{fs_md, radius_lg, theme};
use crate::shared::{Haptic, TOUCH, haptic};

use super::Shell;
use crate::screens;
use crate::ui::{Action, Cx, Ui as _, argb, col, depth, row, text};

const TOAST_FOR: Duration = Duration::from_secs(5);

pub(crate) struct Menu {
    pub(crate) title: Option<String>,
    pub(crate) items: Vec<MenuItem>,
}

pub(crate) struct MenuItem {
    pub(crate) label: String,
    pub(crate) danger: bool,
    pub(crate) act: Action,
}

impl MenuItem {
    pub(crate) fn new(
        label: impl Into<String>,
        act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            danger: false,
            act: Rc::new(act),
        }
    }

    #[must_use]
    pub(crate) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

pub(crate) struct Confirm {
    pub(crate) title: String,
    pub(crate) message: Option<String>,
    pub(crate) action: String,
    pub(crate) danger: bool,
    pub(crate) act: Action,
}

pub(super) enum PendingPopup {
    Menu(Vec<Action>),
    Confirm(Action),
}

pub(crate) struct Toast {
    pub(crate) text: String,
    pub(crate) undo: Action,
    seq: u64,
}

pub(super) fn drawer(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let fill = |element: Element| {
        element
            .absolute()
            .prop("top", 0.0_f32)
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32)
    };
    fill(depth())
        .with_key("drawer")
        .prop("drawer", if shell.nav.drawer { 1.0_f32 } else { 0.0 })
        .with_child(
            fill(col())
                .bg(t.shadow)
                .label("Close menu")
                .tap(Shell::close_drawer),
        )
        .with_child(
            fill(row())
                .align("stretch")
                .with_child(screens::drawer::view(shell, cx).bg(t.bg_panel).grow(5.0))
                .with_child(col().grow(1.0)),
        )
}

impl Toast {
    pub(super) fn view(&self, in_chat: bool, cx: &App) -> Element {
        let t = theme(cx);
        let undo = Rc::clone(&self.undo);
        let note = row()
            .bg(t.text)
            .radius(radius_lg())
            .pad_h(16.0)
            .min_h(48.0)
            .gap(16.0)
            .align("center")
            .justify("center")
            .with_child(
                text(self.text.clone())
                    .size(fs_md())
                    .fg(t.bg_app)
                    .lines(2)
                    .grow(1.0),
            )
            .with_child(
                row()
                    .min_h(TOUCH)
                    .pad_h(12.0)
                    .justify("center")
                    .radius(radius_lg())
                    .press(t.bg_app.opacity(0.14))
                    .label("Undo")
                    .with_child(text("Undo").size(fs_md()).bold().fg(t.bg_app))
                    .tap(move |shell, cx| {
                        shell.toast = None;
                        undo(shell, cx);
                        shell.refresh();
                    }),
            );
        // Sits above the composer when the host reports the composer's layout, so a toast
        // never covers the field.
        let composer = if in_chat {
            crate::shared::motion::size("composer", cx).map_or(0.0, |(_, height)| height)
        } else {
            0.0
        };
        row()
            .absolute()
            .prop("left", 16.0_f32)
            .prop("right", 16.0_f32)
            .prop("bottom", 24.0_f32 + composer)
            .with_key("toast")
            .prop("live", true)
            .justify("center")
            .with_child(note)
    }
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl Shell {
    pub(crate) fn show_menu(&mut self, menu: Menu, cx: &App) {
        if menu.items.is_empty() {
            return;
        }
        loom_android::call("keyboard_hide", "");
        self.popups += 1;
        let seq = self.popups;
        let t = theme(cx);
        let mut payload = String::new();
        let _ = write!(
            payload,
            "{{\"seq\":{seq},\"dark\":{},\"dangerColor\":{}",
            t.is_dark(),
            argb(t.danger)
        );
        if let Some(title) = &menu.title {
            payload.push_str(",\"title\":");
            push_json_str(&mut payload, title);
        }
        payload.push_str(",\"items\":[");
        let mut actions = Vec::with_capacity(menu.items.len());
        for (ix, item) in menu.items.into_iter().enumerate() {
            if ix > 0 {
                payload.push(',');
            }
            payload.push_str("{\"label\":");
            push_json_str(&mut payload, &item.label);
            let _ = write!(payload, ",\"danger\":{}}}", item.danger);
            actions.push(item.act);
        }
        payload.push_str("]}");
        self.popup = Some((seq, PendingPopup::Menu(actions)));
        loom_android::call("popup_menu", &payload);
    }

    pub(crate) fn show_confirm(&mut self, confirm: Confirm, cx: &App) {
        loom_android::call("keyboard_hide", "");
        self.popups += 1;
        let seq = self.popups;
        let t = theme(cx);
        let mut payload = String::new();
        let _ = write!(
            payload,
            "{{\"seq\":{seq},\"dark\":{},\"dangerColor\":{},\"danger\":{},\"title\":",
            t.is_dark(),
            argb(t.danger),
            confirm.danger
        );
        push_json_str(&mut payload, &confirm.title);
        if let Some(message) = &confirm.message {
            payload.push_str(",\"message\":");
            push_json_str(&mut payload, message);
        }
        payload.push_str(",\"confirm\":");
        push_json_str(&mut payload, &confirm.action);
        payload.push_str(",\"cancel\":\"Cancel\"}");
        self.popup = Some((seq, PendingPopup::Confirm(confirm.act)));
        loom_android::call("popup_confirm", &payload);
    }

    pub(crate) fn dismiss_popup(&mut self) {
        if self.popup.take().is_some() {
            loom_android::call("popup_dismiss", "");
        }
    }

    pub(super) fn popup_answered(&mut self, seq: u64, choice: i32, cx: &mut Cx<'_>) {
        if self.popup.as_ref().is_none_or(|(s, _)| *s != seq) {
            return;
        }
        let Some((_, pending)) = self.popup.take() else {
            return;
        };
        if choice < 0 {
            return;
        }
        match pending {
            PendingPopup::Menu(actions) => {
                if let Ok(ix) = usize::try_from(choice)
                    && let Some(act) = actions.get(ix)
                {
                    let act = Rc::clone(act);
                    act(self, cx);
                    self.refresh();
                }
            }
            PendingPopup::Confirm(act) => {
                if choice == 0 {
                    act(self, cx);
                    self.refresh();
                }
            }
        }
    }

    pub(crate) fn copy(words: &str, cx: &mut Cx<'_>) {
        loom_android::call("copy", words);
        haptic(Haptic::Confirm, cx);
    }

    pub(crate) fn toast(
        &mut self,
        words: impl Into<String>,
        undo: Option<Action>,
        cx: &mut Cx<'_>,
    ) {
        let words = words.into();
        let Some(undo) = undo else {
            self.toast = None;
            loom_android::call("toast", &words);
            self.refresh();
            return;
        };
        self.toasts += 1;
        let seq = self.toasts;
        self.toast = Some(Toast {
            text: words,
            undo,
            seq,
        });
        self.refresh();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST_FOR).await;
            _ = this.update(cx, |shell, _| {
                if shell.toast.as_ref().is_some_and(|toast| toast.seq == seq) {
                    shell.toast = None;
                    shell.refresh();
                }
            });
        })
        .detach();
    }
}
