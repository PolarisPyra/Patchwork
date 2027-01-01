//! The app's buttons: Quilt's, with the pointing-hand cursor.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, ElementId, SharedString, Window, prelude::*};
use quilt::button::ButtonCustomVariant;
use quilt::{Button, ButtonVariants as _, Sizable, Size};

use crate::icons::{IconName, icon};
use crate::{radius, theme};

/// The side of a standard square icon button, matching the title bar's buttons.
pub const ICON_BUTTON_SIZE: f32 = 28.;

/// The side of a standard icon button's glyph, matching the title bar's buttons so every glyph
/// sits with consistent room around it.
pub const ICON_BUTTON_ICON: f32 = 18.;

/// A button with the pointing-hand cursor. Its tooltip sits below it.
pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

/// Hover and active colors shared by standard icon and chrome buttons: muted at rest (or bright
/// while `active`), on `bg_hover` with full text contrast under the pointer.
pub fn chrome_button_look(active: bool, cx: &App) -> ButtonCustomVariant {
    let t = *theme(cx);
    let rest = if active { t.text } else { t.text_muted };
    ButtonCustomVariant::new(cx)
        .foreground(rest)
        .hover(t.bg_hover)
        .hover_foreground(t.text)
        .active(t.bg_hover)
        // A press is darker than the hover it follows, so the glyph goes to full contrast,
        // not only under the pointer.
        .active_foreground(t.text)
}

/// A standard square icon button (`28x28`, `18px` Phosphor icon, `radius()` corners, `bg_hover`
/// fill on hover and press), used everywhere outside the sidebar activity bar and window caption
/// buttons.
pub fn icon_button(
    id: impl Into<ElementId>,
    glyph: IconName,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Button {
    button(id)
        .custom(chrome_button_look(active, cx))
        .w(gpui::px(ICON_BUTTON_SIZE))
        .h(gpui::px(ICON_BUTTON_SIZE))
        .p_0()
        .rounded(gpui::px(radius()))
        .accessibility_label(label)
        .child(icon(glyph, ICON_BUTTON_ICON))
}

pub const ACTION_MIN_W: f32 = 88.;

pub fn action_button(id: impl Into<ElementId>) -> Button {
    button(id).min_w(gpui::px(ACTION_MIN_W))
}

pub fn dialog_title(title: impl Into<SharedString>) -> gpui::Div {
    gpui::div()
        .flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(title.into())
        .child(
            gpui::div()
                .flex_none()
                .child(quilt::overlay::DialogAction::close(
                    button("close")
                        .small()
                        .ghost()
                        .icon(quilt::Icon::new("icons/close.svg", None))
                        .accessibility_label("Close"),
                )),
        )
}

#[derive(Default)]
struct ClipboardState {
    copied: bool,
}

type ValueFn = Rc<dyn Fn(&mut Window, &mut App) -> SharedString>;

#[derive(IntoElement)]
pub struct Clipboard {
    id: ElementId,
    value: SharedString,
    value_fn: Option<ValueFn>,
    label: Option<SharedString>,
    tooltip_text: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    size: Size,
}

impl fmt::Debug for Clipboard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Clipboard")
            .field("id", &self.id)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Sizable for Clipboard {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Clipboard {
    #[must_use]
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            value: SharedString::default(),
            value_fn: None,
            label: None,
            tooltip_text: None,
            accessibility_label: None,
            size: Size::XSmall,
        }
    }

    #[must_use]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    #[must_use]
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip_text = Some(tooltip.into());
        self
    }

    #[must_use]
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    #[must_use]
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = value.into();
        self
    }

    #[must_use]
    pub fn value_fn(
        mut self,
        value: impl Fn(&mut Window, &mut App) -> SharedString + 'static,
    ) -> Self {
        self.value_fn = Some(Rc::new(value));
        self
    }
}

impl RenderOnce for Clipboard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| ClipboardState::default());
        let copied = state.read(cx).copied;
        let value = self.value;
        let value_fn = self.value_fn;
        let accessibility_label = self.accessibility_label.or_else(|| {
            self.label
                .is_none()
                .then(|| SharedString::new_static("Copy"))
        });

        button(self.id)
            .icon(if copied {
                IconName::Check
            } else {
                IconName::Copy
            })
            .when_some(self.label, Button::label)
            .ghost()
            .with_size(self.size)
            .when_some(self.tooltip_text, Button::tooltip)
            .when_some(accessibility_label, Button::accessibility_label)
            .when(!copied, |btn| {
                btn.on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let text = value_fn
                        .as_ref()
                        .map_or_else(|| value.clone(), |f| f(window, cx));
                    patchwork_clipboard::write_text(text.to_string(), cx);
                    state.update(cx, |s, cx| {
                        s.copied = true;
                        cx.notify();
                    });
                    let state = state.clone();
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        state.update(cx, |s, cx| {
                            s.copied = false;
                            cx.notify();
                        });
                    })
                    .detach();
                })
            })
    }
}
