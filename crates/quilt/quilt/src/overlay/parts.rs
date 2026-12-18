//! The parts a dialog is made of: its title, header, description and footer, and buttons that
//! close or confirm it.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

use std::rc::Rc;

use gpui::{
    Action, AnyElement, App, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    Refineable as _, RenderOnce, SharedString, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _, px, relative,
};
use quilt_swatch::{radius_lg, theme};

use super::{Cancel, Confirm};
use crate::{Button, ButtonVariants as _};

/// Declares a dialog part: a styled box of children, drawn by `draw` before the caller's style.
macro_rules! dialog_part {
    ($(#[$doc:meta])* $name:ident, |$el:ident, $cx:ident| $draw:expr) => {
        $(#[$doc])*
        #[derive(IntoElement, Default)]
        pub struct $name {
            style: StyleRefinement,
            children: Vec<AnyElement>,
        }

        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }

        impl $name {
            /// An empty part.
            #[must_use]
            pub fn new() -> Self {
                Self::default()
            }
        }

        impl ParentElement for $name {
            fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
                self.children.extend(elements);
            }
        }

        impl Styled for $name {
            fn style(&mut self) -> &mut StyleRefinement {
                &mut self.style
            }
        }

        impl RenderOnce for $name {
            fn render(self, _: &mut Window, $cx: &mut App) -> impl IntoElement {
                let $el = div();
                let mut el = $draw;
                el.style().refine(&self.style);
                el.children(self.children)
            }
        }
    };
}

dialog_part!(
    /// A dialog's title: the base text size, semibold.
    DialogTitle,
    |el, _cx| el
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(relative(1.25))
);

dialog_part!(
    /// The top of a dialog: its title and description, stacked.
    DialogHeader,
    |el, _cx| el.flex().flex_col().gap_2()
);

dialog_part!(
    /// A dialog's description: small, in the muted text color.
    DialogDescription,
    |el, cx| el.text_sm().text_color(theme(cx).text_muted)
);

dialog_part!(
    /// The bottom of a dialog: its buttons, in a row at the end.
    DialogFooter,
    |el, _cx| el
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .justify_end()
        .line_height(relative(1.25))
        .rounded_b(px(radius_lg()))
);

/// A button that closes or confirms the dialog it is in, wherever focus is.
#[derive(IntoElement)]
pub struct DialogAction {
    button: Button,
    action: Rc<dyn Action>,
    anchor_key: &'static str,
}

impl std::fmt::Debug for DialogAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DialogAction")
            .field("action", &self.action.name())
            .finish_non_exhaustive()
    }
}

impl DialogAction {
    /// `button`, cancelling and closing its dialog when pressed.
    #[must_use]
    pub fn close(button: Button) -> Self {
        Self {
            button,
            action: Rc::new(Cancel),
            anchor_key: "dialog-close-anchor",
        }
    }

    /// `button`, confirming its dialog when pressed.
    #[must_use]
    pub fn confirm(button: Button) -> Self {
        Self {
            button,
            action: Rc::new(Confirm),
            anchor_key: "dialog-ok-anchor",
        }
    }
}

impl RenderOnce for DialogAction {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // The action is sent from a node inside the dialog rather than from whatever holds
        // focus, so the press reaches this dialog even when focus is elsewhere.
        let anchor = window
            .use_keyed_state(self.anchor_key, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let action = self.action;
        self.button
            // Zero size and out of the flow: never hovered, so it takes no focus or Tab stop.
            .child(div().absolute().size_0().track_focus(&anchor))
            .on_click(move |_, window, cx| anchor.dispatch_action(action.as_ref(), window, cx))
    }
}

/// The words on an alert dialog's buttons, and whether it has a Cancel button.
#[derive(Debug, Clone, Default)]
pub struct DialogButtonProps {
    ok_text: Option<SharedString>,
    cancel_text: Option<SharedString>,
    show_cancel: bool,
}

impl DialogButtonProps {
    /// The OK button's words.
    #[must_use]
    pub fn ok_text(mut self, text: impl Into<SharedString>) -> Self {
        self.ok_text = Some(text.into());
        self
    }

    /// The Cancel button's words.
    #[must_use]
    pub fn cancel_text(mut self, text: impl Into<SharedString>) -> Self {
        self.cancel_text = Some(text.into());
        self
    }

    /// Whether there is a Cancel button beside OK.
    #[must_use]
    pub fn show_cancel(mut self, show: bool) -> Self {
        self.show_cancel = show;
        self
    }

    /// The footer of an alert dialog: Cancel, when shown, then OK.
    pub(crate) fn footer(&self) -> DialogFooter {
        let ok = self.ok_text.clone().unwrap_or_else(|| "OK".into());
        let cancel = self.cancel_text.clone().unwrap_or_else(|| "Cancel".into());
        DialogFooter::new()
            .when(self.show_cancel, |footer| {
                footer.child(DialogAction::close(Button::new("cancel").label(cancel)))
            })
            .child(DialogAction::confirm(Button::new("ok").label(ok).primary()))
    }
}
