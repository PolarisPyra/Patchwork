//! The search pill of a list screen: a gpui-kit [`Input`] that widens out of the round search
//! button on a spring and shrinks back into it, filtering the list as it is typed in.
//!
//! The field says when it loses focus, as when the keyboard is put away with the system's own
//! button, and the search then closes back to its button.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::rc::Rc;

use gpui::component::input::{Input, InputEvent, InputState};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnimationExt as _, AnyElement, App, AppContext as _, Context, ElementId, Entity, FocusHandle,
    Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    SpringAnimation, SpringConfig, StatefulInteractiveElement as _, Styled as _, Subscription,
    TextInputAction, Window, div, px, relative,
};
use patchwork_design_theme::{Theme, fs_md};

use patchwork_mobile_shared::{BUTTON_GAP, TOUCH};

/// The spring the pill widens and shrinks on: critically damped, so it settles in about a third
/// of a second without running past the row's ends.
const SPRING: SpringConfig = SpringConfig::new(300., 34.6, 1.);

/// How close to its end the spring has to come to rest.
const REST: f32 = 0.002;

/// A list's search: the field, and whether the pill is out.
#[derive(Debug)]
pub(crate) struct Search {
    field: Entity<InputState>,
    /// Whether the pill is open or opening, rather than closed or closing. Shared with the pill's
    /// tap handler, which must see it as it is when the tap lands, not as it was drawn.
    open: Rc<Cell<bool>>,
    /// Counts the times it was shut at once, so the next pill starts a new spring at rest.
    resets: usize,
}

impl Search {
    /// Makes a search whose empty field shows `placeholder`, for the view `V` that finds it
    /// with `of`. The view redraws as the text changes and closes the search when the field
    /// loses focus; keep the returned subscription for as long as the view lives.
    pub(crate) fn new<V: 'static>(
        placeholder: &'static str,
        of: fn(&mut V) -> &mut Self,
        window: &mut Window,
        cx: &mut Context<'_, V>,
    ) -> (Self, Subscription) {
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .input_action(TextInputAction::Search)
        });
        let events = cx.subscribe_in(
            &field,
            window,
            move |view, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::Blur => {
                    of(view).close(window, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } | InputEvent::Focus => {}
            },
        );
        let search = Self {
            field,
            open: Rc::default(),
            resets: 0,
        };
        (search, events)
    }

    /// The text typed in the field.
    pub(crate) fn query(&self, cx: &App) -> SharedString {
        self.field.read(cx).value()
    }

    /// The field's focus handle.
    pub(crate) fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }

    /// Whether the pill is open or opening.
    pub(crate) fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Opens the search with the keyboard up, or closes and clears it.
    pub(crate) fn toggle(&mut self, window: &mut Window, cx: &mut App) {
        if self.open.get() {
            self.close(window, cx);
        } else {
            self.open.set(true);
            self.field.update(cx, |field, cx| field.focus(window, cx));
            window.request_virtual_keyboard();
        }
    }

    /// Closes the search back into its button, clears it and puts the keyboard away. Does
    /// nothing when it is closed already.
    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut App) {
        close(&self.open, &self.field, window, cx);
    }

    /// Closes and clears the search at once, with no animation, as when the screen shows other
    /// content.
    pub(crate) fn shut(&mut self, window: &mut Window, cx: &mut App) {
        self.open.set(false);
        self.resets += 1;
        self.clear(window, cx);
    }

    fn clear(&self, window: &mut Window, cx: &mut App) {
        self.field
            .update(cx, |field, cx| field.set_value("", window, cx));
    }

    /// The pill with `id`, which grows out of the search button at its end and stretches leftward
    /// to fill the row, the field fading in as it goes. A tap on it outside the text gives the
    /// field the keyboard, and a tap anywhere off it closes the search, as the search button
    /// over its end does. It is there even while closed, as the button's own circle under it.
    pub(crate) fn pill<V: 'static>(
        &self,
        id: &'static str,
        window: &Window,
        t: &Theme,
        cx: &mut Context<'_, V>,
    ) -> AnyElement {
        let open = self.open.get();
        let live = Rc::clone(&self.open);
        let focused = self.field.focus_handle(cx).is_focused(window);
        let field = self.field.clone();
        let (outside, field_out) = (Rc::clone(&self.open), self.field.clone());
        let input = Input::new(&self.field)
            .appearance(false)
            .px_0()
            .text_size(px(fs_md()))
            .text_color(t.text);
        let spring = SpringAnimation::new(SPRING)
            .to(if open { 1. } else { 0. })
            .from(0.)
            .with_epsilon(REST);
        div()
            .id(id)
            .flex_none()
            .min_w(px(TOUCH))
            .overflow_hidden()
            .h(px(TOUCH))
            .flex()
            .items_center()
            .rounded_full()
            .bg(t.bg_hover)
            .border_1()
            .border_color(if focused { t.border_strong } else { t.border })
            .on_mouse_down_out(move |_, window, cx| {
                close(&outside, &field_out, window, cx);
                window.refresh();
            })
            .on_click(move |_, window, cx| {
                // The tap that closes the search lands on the pill's end too; it must not bring
                // the keyboard back.
                if live.get() {
                    field.update(cx, |field, cx| field.focus(window, cx));
                    window.request_virtual_keyboard();
                }
            })
            .with_spring(
                ElementId::from((SharedString::from(id), self.resets)),
                spring,
                move |pill, amount: f32| {
                    let amount = amount.clamp(0., 1.);
                    pill.w(relative(amount)).when(open || amount > 0., |pill| {
                        // The padding sits on the field, not the pill, so the closed pill is
                        // the button's circle; the right one leaves room for the search button
                        // over the pill's end.
                        pill.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pl_4()
                                .mr(px(TOUCH + BUTTON_GAP))
                                .opacity(amount)
                                .child(input),
                        )
                    })
                },
            )
            .into_any_element()
    }
}

/// Closes the search whose pill is `open` and whose field is `field` back into its button, clears
/// it and puts the keyboard away. Does nothing when it is closed already.
fn close(open: &Cell<bool>, field: &Entity<InputState>, window: &mut Window, cx: &mut App) {
    if !open.replace(false) {
        return;
    }
    field.update(cx, |field, cx| field.set_value("", window, cx));
    if field.focus_handle(cx).is_focused(window) {
        window.blur(cx);
    }
    window.dismiss_virtual_keyboard();
}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, IntoElement, Modifiers, ParentElement as _, Render, TestAppContext,
        VisualTestContext, Window, div, point, px,
    };
    use patchwork_design_theme::Theme;

    use super::Search;

    /// A view holding a search, as a list screen does.
    struct Host {
        search: Search,
        _events: gpui::Subscription,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
            div().child(self.search.pill("search", window, &Theme::dark(), cx))
        }
    }

    fn search_of(host: &mut Host) -> &mut Search {
        &mut host.search
    }

    fn host(cx: &mut TestAppContext) -> (gpui::Entity<Host>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
        });
        cx.add_window_view(|window, cx| {
            let (search, events) = Search::new("Search", search_of, window, cx);
            Host {
                search,
                _events: events,
            }
        })
    }

    #[gpui::test]
    fn opening_gives_the_field_focus(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        cx.update(|window, cx| {
            host.update(cx, |host, cx| host.search.toggle(window, cx));
            let host = host.read(cx);
            assert!(host.search.is_open());
            assert!(host.search.focus_handle(cx).is_focused(window));
        });
    }

    #[gpui::test]
    fn the_field_losing_focus_closes_and_clears_the_search(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        // Focus changes are only told in an active window.
        cx.update(|window, _| window.activate_window());
        cx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.search.toggle(window, cx);
                host.search
                    .field
                    .update(cx, |field, cx| field.set_value("patch", window, cx));
            });
        });
        // The field hears it lost focus when a frame drawn with it focused is followed by one
        // without.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx.update(Window::blur);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        cx.update(|_, cx| {
            let host = host.read(cx);
            assert!(!host.search.is_open());
            assert_eq!(host.search.query(cx), "");
        });
    }

    #[gpui::test]
    fn a_tap_off_the_pill_closes_and_clears_the_search(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        cx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.search.toggle(window, cx);
                host.search
                    .field
                    .update(cx, |field, cx| field.set_value("patch", window, cx));
            });
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(point(px(400.), px(600.)), Modifiers::none());
        cx.update(|_, cx| {
            let host = host.read(cx);
            assert!(!host.search.is_open());
            assert_eq!(host.search.query(cx), "");
        });
    }

    #[gpui::test]
    fn a_tap_on_the_open_pill_keeps_the_search_open(cx: &mut TestAppContext) {
        let (host, cx) = host(cx);
        cx.update(|window, cx| host.update(cx, |host, cx| host.search.toggle(window, cx)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(point(px(10.), px(10.)), Modifiers::none());
        cx.update(|_, cx| assert!(host.read(cx).search.is_open()));
    }
}
