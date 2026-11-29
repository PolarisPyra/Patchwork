//! The confirm dialog drawn for every `window.prompt`, in place of GPUI's plain fallback.
//!
//! It opens as a gpui-kit `Dialog`, which brings the scrim, the focus trap and Escape. GPUI's
//! prompt layer only holds an empty view that answers the caller. Cancel is the default: Enter,
//! Escape and a press on the scrim all keep things as they are.

// Rust guideline compliant 2026-11-28

use gpui::{
    App, EventEmitter, FocusHandle, Focusable, PromptButton, PromptHandle, PromptLevel,
    PromptResponse, RenderablePromptHandle, Role, SharedString, WeakEntity, Window, div,
    prelude::*, px,
};

use gpui::component::WindowExt as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::dialog::{DialogDescription, DialogFooter, DialogHeader, DialogTitle};

/// The dialog's width, as the kit's alert dialog draws it.
const WIDTH: f32 = 360.;

pub fn build(
    level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let order = button_order(actions);
    let cancel = order.first().copied().unwrap_or(0);
    let focus = cx.focus_handle();
    let host = cx.new(|_| Host {
        focus: focus.clone(),
    });
    let confirm = cx.new(|_| Confirm {
        danger: is_danger(level),
        title: message.into(),
        detail: detail.map(|d| d.to_string().into()),
        actions: actions.to_vec(),
        order,
        focus: focus.clone(),
        host: host.downgrade(),
    });
    // The prompt layer keeps the focus it found, to give back when answered, so it is handed
    // the view before the dialog takes focus.
    let renderable = handle.with_view(host.clone(), window, cx);
    window.open_dialog(cx, move |dialog, _, _| {
        let host = host.downgrade();
        dialog
            .w(px(WIDTH))
            .close_button(false)
            .child(confirm.clone())
            // Escape, Enter and a press on the scrim close it; any of them keeps things as they
            // are. A button already answered, and a second answer is dropped.
            .on_close(move |_, _, cx| answer(&host, cancel, cx))
    });
    // The kit focuses its own layer; the dialog's content takes it back so its keys reach it.
    window.focus(&focus, cx);
    renderable
}

/// The buttons left to right, as indexes into `actions`: the cancel button first, then the rest
/// in the order asked.
fn button_order(actions: &[PromptButton]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..actions.len())
        .filter(|&i| actions[i].is_cancel())
        .collect();
    order.extend((0..actions.len()).filter(|&i| !actions[i].is_cancel()));
    order
}

/// A warning asks before something that deletes, discards or removes, so its confirming button is
/// red. An informational prompt's is the plain primary.
fn is_danger(level: PromptLevel) -> bool {
    level != PromptLevel::Info
}

fn answer(host: &WeakEntity<Host>, ix: usize, cx: &mut App) {
    let _ = host.update(cx, |_, cx| cx.emit(PromptResponse(ix)));
}

/// What GPUI's prompt layer draws: nothing, so the kit's dialog beneath takes the input.
struct Host {
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for Host {}

impl Focusable for Host {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// The dialog's body: the question and its buttons.
struct Confirm {
    /// The confirming buttons are red, as when they delete or remove.
    danger: bool,
    title: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    /// The buttons left to right, as indexes into `actions`.
    order: Vec<usize>,
    focus: FocusHandle,
    host: WeakEntity<Host>,
}

impl Render for Confirm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut buttons = DialogFooter::new();
        for &ix in &self.order {
            let action = &self.actions[ix];
            let button = patchwork_design_theme::button(ix)
                .label(action.label().clone())
                .accessibility_label(action.label().clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    // Answer first: closing the dialog answers Cancel, which is then dropped.
                    answer(&this.host, ix, cx);
                    window.close_dialog(cx);
                }));
            buttons = buttons.child(match (action.is_cancel(), self.danger) {
                (false, true) => button.danger(),
                (false, false) => button.primary(),
                (true, _) => button,
            });
        }
        div()
            .id("prompt")
            .role(Role::AlertDialog)
            .aria_label(self.title.clone())
            .track_focus(&self.focus)
            .flex()
            .flex_col()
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
            .child(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_comes_first_then_the_rest_in_order() {
        let actions = [
            PromptButton::ok("Delete"),
            PromptButton::cancel("Keep"),
            PromptButton::new("Archive"),
        ];
        assert_eq!(button_order(&actions), vec![1, 0, 2]);
    }

    #[test]
    fn only_informational_prompts_confirm_in_the_plain_colour() {
        assert!(is_danger(PromptLevel::Critical));
        assert!(is_danger(PromptLevel::Warning));
        assert!(!is_danger(PromptLevel::Info));
    }
}
