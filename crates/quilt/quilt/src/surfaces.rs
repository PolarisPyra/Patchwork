//! The surfaces Quilt's controls float over the window: a tooltip and a menu's card.

use gpui::{
    Action, AnyElement, App, Div, ElementId, SharedString, Stateful, Window, div, prelude::*, px,
};
use quilt_seam::{POPOVER_PAD, POPOVER_WIDTH};

use crate::button::TooltipAction;
use quilt_swatch::{Theme, font_ui, radius, theme};

/// A tooltip's box: `text`, and the key that runs `action` beside it when it has one.
pub fn tooltip_box(
    text: SharedString,
    action: Option<TooltipAction>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let t = *theme(cx);
    let key = action.and_then(|(action, context)| {
        key_for(action.as_ref().as_ref(), context.as_deref(), window)
    });
    div()
        .flex()
        .flex_row()
        .items_center()
        .font_family(font_ui())
        .bg(t.bg_elevated)
        .text_color(t.text)
        .border_1()
        .border_color(t.border)
        .shadow_md()
        .rounded(px(radius()))
        .justify_between()
        .py_0p5()
        .px_2()
        .text_sm()
        .gap_3()
        .child(div().min_w_0().overflow_hidden().child(text))
        .when_some(key, |this, key| {
            this.child(
                div()
                    .text_xs()
                    .flex_shrink_0()
                    .text_color(t.text_muted)
                    .child(key),
            )
        })
        .into_any_element()
}

#[cfg(feature = "kit")]
fn key_for(action: &dyn Action, context: Option<&str>, window: &Window) -> Option<AnyElement> {
    gpui::component::kbd::Kbd::binding_for_action(action, context, window)
        .map(|kbd| kbd.appearance(false).into_any_element())
}

/// Without gpui-component, a tooltip shows no key.
#[cfg(not(feature = "kit"))]
fn key_for(_: &dyn Action, _: Option<&str>, _: &Window) -> Option<AnyElement> {
    None
}

/// The card a menu beside a held row is drawn on, at `at`, with corners of `corner`.
pub fn popover_card(
    id: impl Into<ElementId>,
    at: (f32, f32),
    corner: f32,
    t: &Theme,
) -> Stateful<Div> {
    div()
        .flex()
        .flex_col()
        .id(id)
        .absolute()
        .left(px(at.0))
        .top(px(at.1))
        .w(px(POPOVER_WIDTH))
        .occlude()
        .p(px(POPOVER_PAD))
        .rounded(px(corner))
        .bg(t.bg_elevated)
        .border_1()
        .border_color(t.border)
        .shadow_lg()
}
