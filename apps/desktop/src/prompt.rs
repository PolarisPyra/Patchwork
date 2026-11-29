//! The confirm dialog, drawn from gpui-kit's dialog parts: header, title, description, footer.
//!
//! It is drawn for every `window.prompt` in place of GPUI's plain fallback.
//! The cancel button is the default, so Enter keeps; Escape and a press outside the dialog cancel
//! too.

// Rust guideline compliant 2026-10-09

use gpui::{
    App, EventEmitter, FocusHandle, Focusable, KeyDownEvent, MouseButton, PromptButton,
    PromptHandle, PromptLevel, PromptResponse, RenderablePromptHandle, Role, SharedString, Window,
    div, prelude::*, px,
};

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};
use gpui::component::ThemeStyled as _;
use patchwork_design_theme::theme;

pub fn build(
    level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    // The cancel button sits first, then the rest in the order asked.
    let mut order: Vec<usize> = (0..actions.len())
        .filter(|&i| actions[i].is_cancel())
        .collect();
    order.extend((0..actions.len()).filter(|&i| !actions[i].is_cancel()));
    let cancel = order.first().copied().unwrap_or(0);
    let view = cx.new(|cx| Confirm {
        danger: level != PromptLevel::Info,
        title: message.into(),
        detail: detail.map(|d| d.to_string().into()),
        actions: actions.to_vec(),
        order,
        cancel,
        active: cancel,
        keyboard: false,
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

struct Confirm {
    /// The confirming buttons are red, as when they delete or remove.
    danger: bool,
    title: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    /// The buttons left to right, as indexes into `actions`.
    order: Vec<usize>,
    cancel: usize,
    /// The button Enter presses.
    active: usize,
    /// Whether the keyboard moved, so the active button shows its ring.
    keyboard: bool,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for Confirm {}

impl Focusable for Confirm {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Confirm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *theme(cx);
        let mut buttons = DialogFooter::new();
        for &ix in &self.order {
            let action = &self.actions[ix];
            let confirm = !action.is_cancel();
            let button = Button::new(ix)
                .label(action.label().clone())
                .accessibility_label(action.label().clone())
                .h_7()
                .px_3p5()
                .when(self.keyboard && self.active == ix, |b| {
                    b.border_2().border_color(t.accent)
                })
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(PromptResponse(ix));
                }));
            buttons = buttons.child(match (confirm, self.danger) {
                (true, true) => button.danger(),
                (true, false) => button.primary(),
                (false, _) => button,
            });
        }
        let cancel = self.cancel;
        div()
            .id("prompt")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(cancel))),
            )
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let at = this
                    .order
                    .iter()
                    .position(|&i| i == this.active)
                    .unwrap_or(0);
                match e.keystroke.key.as_str() {
                    "escape" => cx.emit(PromptResponse(this.cancel)),
                    "enter" | "space" => cx.emit(PromptResponse(this.active)),
                    "tab" | "right" | "left" => {
                        let back = e.keystroke.key == "left" || e.keystroke.modifiers.shift;
                        let n = this.order.len();
                        let next = (if back { at + n - 1 } else { at + 1 }) % n.max(1);
                        this.active = this.order.get(next).copied().unwrap_or(this.cancel);
                        this.keyboard = true;
                        cx.notify();
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .id("prompt-dialog")
                    .role(Role::Dialog)
                    .aria_label(self.title.clone())
                    .w(px(360.))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .popover_style(cx)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .p_4()
                    .gap_4()
                    .child(
                        DialogHeader::new()
                            .child(DialogTitle::new().child(self.title.clone()))
                            .children(
                                self.detail
                                    .clone()
                                    .map(|detail| DialogDescription::new().child(detail)),
                            ),
                    )
                    .child(buttons),
            )
    }
}
