//! The app's buttons: gpui-kit's, with the pointing-hand cursor.

// Rust guideline compliant 2026-11-29

use gpui::ElementId;
use gpui::component::button::Button;
use gpui::prelude::*;

/// A gpui-kit button that shows the pointing-hand cursor on hover. gpui-kit gives its buttons the
/// arrow, so the app builds every desktop button here instead of with [`Button::new`].
pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id).cursor_pointer()
}

/// The narrowest an [`action_button`] gets, so a row's OK and Cancel come out one size.
pub const ACTION_MIN_W: f32 = 88.;

/// A labelled button that does something in a dialog, a form or a settings row: the kit's
/// medium button, 32px tall with 14px text, so its label reads at a glance.
///
/// Icon-only buttons and the buttons in dense strips (tabs, toolbars, hunk headers) keep the
/// kit's smaller sizes.
pub fn action_button(id: impl Into<ElementId>) -> Button {
    // The kit's default size is medium.
    button(id).min_w(gpui::px(ACTION_MIN_W))
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, Window, div, prelude::*, px};

    use super::{ACTION_MIN_W, action_button, button};

    /// One button, wrapped so its drawn size can be read back.
    struct One(fn() -> gpui::component::button::Button);

    impl Render for One {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().flex().items_start().child(
                div()
                    .flex_none()
                    .debug_selector(|| "button".into())
                    .child((self.0)()),
            )
        }
    }

    fn drawn(
        make: fn() -> gpui::component::button::Button,
        cx: &mut TestAppContext,
    ) -> gpui::Size<gpui::Pixels> {
        cx.update(gpui::init);
        let (_, cx) = cx.add_window_view(|_, _| One(make));
        cx.run_until_parked();
        cx.debug_bounds("button").expect("the button is drawn").size
    }

    #[gpui::test]
    fn a_short_label_still_gets_the_full_action_size(cx: &mut TestAppContext) {
        let size = drawn(|| action_button("ok").label("OK"), cx);
        assert_eq!(size.height, px(32.));
        assert_eq!(size.width, px(ACTION_MIN_W));
    }

    #[gpui::test]
    fn an_action_button_is_bigger_than_a_small_one(cx: &mut TestAppContext) {
        use gpui::component::Sizable as _;
        let small = drawn(|| button("s").small().label("Save changes"), cx);
        let action = drawn(|| action_button("a").label("Save changes"), cx);
        assert!(action.height > small.height, "{action:?} vs {small:?}");
        assert!(action.width > small.width, "{action:?} vs {small:?}");
    }
}
