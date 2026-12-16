//! The app's buttons: gpui-kit's, with the pointing-hand cursor.

use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::{IconName as KitIconName, Sizable, Size};
use gpui::{App, ClipboardItem, ElementId, SharedString, Window, prelude::*};

pub fn button(id: impl Into<ElementId>) -> Button {
    // Tooltips sit below what they describe.
    Button::new(id)
        .cursor_pointer()
        .tooltip_placement(gpui::component::Placement::Bottom)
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
                .child(gpui::component::dialog::DialogClose::new().trigger(|btn| {
                    btn.cursor_pointer()
                        .small()
                        .ghost()
                        .icon(KitIconName::Close)
                        .accessibility_label("Close")
                })),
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
                KitIconName::Check
            } else {
                KitIconName::Copy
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
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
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
