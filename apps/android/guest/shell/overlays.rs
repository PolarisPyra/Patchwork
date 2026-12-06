//! What shows over the screens: the app's menu, a sheet of actions, a field asking for a name,
//! and a note at the bottom, maybe with Undo.

// Rust guideline compliant 2026-10-09

use std::rc::Rc;
use std::time::Duration;

use gpui::App;
use loom_core::Element;
use patchwork_design_theme::{fs_md, fs_lg, radius_lg, theme};
use patchwork_mobile::shared::{Haptic, haptic};

use super::Shell;
use crate::screens;
use crate::ui::{Action, Cx, Ui as _, col, depth, icon, input, row, spacer, text};

const TOAST_FOR: Duration = Duration::from_secs(4);

/// A sheet of actions, such as a chat's Rename, Pin and Archive.
pub(crate) struct Menu {
    /// What the actions are on, such as the chat's title.
    pub(crate) title: Option<String>,
    /// The actions, top to bottom.
    pub(crate) items: Vec<MenuItem>,
}

/// One action in a [`Menu`].
pub(crate) struct MenuItem {
    /// The icon's name in `assets/icons`.
    pub(crate) icon: &'static str,
    /// What it does, in words.
    pub(crate) label: String,
    /// Whether it destroys something, so it shows in the danger color.
    pub(crate) danger: bool,
    /// What it does.
    pub(crate) act: Action,
}

impl MenuItem {
    /// An action labeled `label` with icon `icon`.
    pub(crate) fn new(
        icon: &'static str,
        label: impl Into<String>,
        act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
    ) -> Self {
        Self {
            icon,
            label: label.into(),
            danger: false,
            act: Rc::new(act),
        }
    }

    /// Shows the action in the danger color.
    #[must_use]
    pub(crate) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

/// What a prompt does with the text it was given.
pub(crate) type Submit = Rc<dyn Fn(&mut Shell, String, &mut Cx<'_>)>;

/// A field asking for a line of text, such as a chat's new name.
pub(crate) struct Prompt {
    /// What it asks for.
    pub(crate) title: String,
    /// The text so far.
    pub(crate) value: String,
    /// Bumped to put `value` into the field.
    pub(crate) seq: u64,
    /// The confirming button's words.
    pub(crate) confirm: String,
    /// What to do with the text.
    pub(crate) submit: Submit,
}

/// A note at the bottom of the screen.
pub(crate) struct Toast {
    /// What it says.
    pub(crate) text: String,
    /// What Undo does, when it has one.
    pub(crate) undo: Option<Action>,
    seq: u64,
}

fn scrim(cx: &App, close: impl Fn(&mut Shell, &mut Cx<'_>) + 'static) -> Element {
    col()
        .absolute()
        .prop("top", 0.0_f32)
        .prop("left", 0.0_f32)
        .prop("right", 0.0_f32)
        .prop("bottom", 0.0_f32)
        .bg(theme(cx).shadow)
        .tap(close)
}

/// The app's menu, slid out over the screen with a scrim beside it that puts it away.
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
                .tap(|shell, _| shell.close_drawer()),
        )
        .with_child(
            fill(row())
                .align("stretch")
                .with_child(screens::drawer::view(shell, cx).bg(t.bg_panel).grow(5.0))
                .with_child(col().grow(1.0)),
        )
}

impl Menu {
    pub(super) fn view(&self, cx: &App) -> Element {
        let t = theme(cx);
        let mut sheet = col()
            .absolute()
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32)
            .bg(t.bg_elevated)
            .radius(radius_lg())
            .pad_v(8.0)
            .pad_bottom(16.0);
        if let Some(title) = &self.title {
            sheet = sheet.with_child(
                text(title.clone())
                    .size(fs_md())
                    .fg(t.text_muted)
                    .lines(1)
                    .pad_h(20.0)
                    .pad_v(12.0),
            );
        }
        for (index, item) in self.items.iter().enumerate() {
            let tint = if item.danger { t.danger } else { t.text };
            let act = Rc::clone(&item.act);
            sheet = sheet.with_child(
                row()
                    .with_key(format!("item-{index}"))
                    .h(52.0)
                    .pad_h(20.0)
                    .gap(16.0)
                    .press(t.bg_hover)
                    .with_child(icon(item.icon, 22.0, tint))
                    .with_child(text(item.label.clone()).size(fs_lg()).fg(tint))
                    .tap(move |shell, cx| {
                        shell.menu = None;
                        act(shell, cx);
                        shell.refresh();
                    }),
            );
        }
        col()
            .absolute()
            .prop("top", 0.0_f32)
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32)
            .with_key("menu")
            .with_child(scrim(cx, |shell, _| {
                shell.menu = None;
                shell.refresh();
            }))
            .with_child(sheet)
    }
}

impl Prompt {
    pub(super) fn view(&self, cx: &App) -> Element {
        let t = theme(cx);
        let submit = Rc::clone(&self.submit);
        let confirm = Rc::clone(&self.submit);
        let field = input(&self.value, self.seq)
            .prop("focused", true)
            .prop("action", "done")
            .size(fs_lg())
            .fg(t.text)
            .bg(t.bg_input)
            .radius(patchwork_mobile::shared::CONTROL_RADIUS)
            .pad_h(12.0)
            .pad_v(10.0)
            .on_text(|shell, value, _| {
                if let Some(prompt) = &mut shell.prompt {
                    prompt.value = value;
                }
            })
            .on_submit(move |shell, cx| {
                if let Some(prompt) = shell.prompt.take() {
                    submit(shell, prompt.value, cx);
                }
            });
        let card = col()
            .absolute()
            .prop("left", 24.0_f32)
            .prop("right", 24.0_f32)
            .prop("top", 120.0_f32)
            .bg(t.bg_elevated)
            .radius(radius_lg())
            .pad(20.0)
            .gap(16.0)
            .with_child(text(self.title.clone()).size(fs_lg()).bold().fg(t.text))
            .with_child(field)
            .with_child(
                row()
                    .gap(8.0)
                    .with_child(spacer())
                    .with_child(
                        text("Cancel")
                            .size(fs_md())
                            .fg(t.text_muted)
                            .pad_h(12.0)
                            .pad_v(10.0)
                            .tap(|shell, _| {
                                shell.prompt = None;
                                shell.refresh();
                            }),
                    )
                    .with_child(
                        text(self.confirm.clone())
                            .size(fs_md())
                            .bold()
                            .fg(t.accent_text)
                            .pad_h(12.0)
                            .pad_v(10.0)
                            .tap(move |shell, cx| {
                                if let Some(prompt) = shell.prompt.take() {
                                    confirm(shell, prompt.value, cx);
                                }
                                shell.refresh();
                            }),
                    ),
            );
        col()
            .absolute()
            .prop("top", 0.0_f32)
            .prop("left", 0.0_f32)
            .prop("right", 0.0_f32)
            .prop("bottom", 0.0_f32)
            .with_key("prompt")
            .with_child(scrim(cx, |shell, _| {
                shell.prompt = None;
                shell.refresh();
            }))
            .with_child(card)
    }
}

impl Toast {
    pub(super) fn view(&self, cx: &App) -> Element {
        let t = theme(cx);
        let mut note = row()
            .bg(t.text)
            .radius(patchwork_mobile::shared::CONTROL_RADIUS)
            .pad_h(16.0)
            .min_h(48.0)
            .gap(16.0)
            .align("center")
            .justify("center")
            .with_child(text(self.text.clone()).size(fs_md()).fg(t.bg_app));
        if let Some(undo) = &self.undo {
            let undo = Rc::clone(undo);
            note = note.with_child(
                text("Undo")
                    .size(fs_md())
                    .bold()
                    .fg(t.bg_app)
                    .pad_v(12.0)
                    .tap(move |shell, cx| {
                        shell.toast = None;
                        undo(shell, cx);
                        shell.refresh();
                    }),
            );
        }
        row()
            .absolute()
            .prop("left", 16.0_f32)
            .prop("right", 16.0_f32)
            .prop("bottom", 24.0_f32)
            .with_key("toast")
            .justify("center")
            .with_child(note)
    }
}

impl Shell {
    /// Shows `menu` over the screen.
    pub(crate) fn show_menu(&mut self, menu: Menu) {
        loom_android::call("keyboard_hide", "");
        self.menu = Some(menu);
        self.refresh();
    }

    /// Asks for a line of text, starting from `value`, and runs `submit` with it.
    pub(crate) fn ask(
        &mut self,
        title: impl Into<String>,
        value: impl Into<String>,
        confirm: impl Into<String>,
        submit: impl Fn(&mut Shell, String, &mut Cx<'_>) + 'static,
    ) {
        self.toasts += 1;
        self.prompt = Some(Prompt {
            title: title.into(),
            value: value.into(),
            seq: self.toasts,
            confirm: confirm.into(),
            submit: Rc::new(submit),
        });
        self.refresh();
    }

    /// Puts `words` on the clipboard and says so.
    pub(crate) fn copy(&mut self, words: &str, cx: &mut Cx<'_>) {
        loom_android::call("copy", words);
        haptic(Haptic::Confirm, cx);
        self.toast("Copied", None, cx);
    }

    /// Shows `words` at the bottom of the screen for a few seconds, with Undo running `undo`
    /// when there is one.
    pub(crate) fn toast(
        &mut self,
        words: impl Into<String>,
        undo: Option<Action>,
        cx: &mut Cx<'_>,
    ) {
        self.toasts += 1;
        let seq = self.toasts;
        self.toast = Some(Toast {
            text: words.into(),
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
