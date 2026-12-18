//! A text tooltip for GPUI's `tooltip` builder on any element.
//!
//! Adapted from gpui-component 1.0 (Apache-2.0).

// Rust guideline compliant 2026-10-09

use gpui::{
    AnyView, App, AppContext as _, Context, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div,
};

use crate::tooltip_box;

/// A tooltip's text, drawn on Quilt's tooltip box.
struct TextTooltip(SharedString);

impl Render for TextTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The room around the box keeps it clear of the pointer, as the kit's margin did.
        div()
            .p_3()
            .child(tooltip_box(self.0.clone(), None, window, cx))
    }
}

/// A tooltip builder showing `text`, for an element's `tooltip`.
pub fn text_tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| TextTooltip(text.clone())).into()
}
