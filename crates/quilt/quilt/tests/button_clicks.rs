//! A Quilt button acts on a click unless it is disabled or loading, and then the click goes no
//! further than the button either.

use std::cell::Cell;
use std::rc::Rc;

use gpui::base::Disableable as _;
use gpui::{IntoElement, Modifiers, Render, TestAppContext, Window, div, point, prelude::*, px};
use quilt::Button;

struct Harness {
    disabled: bool,
    loading: bool,
    clicks: Rc<Cell<usize>>,
    parent_clicks: Rc<Cell<usize>>,
}

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = Rc::clone(&self.clicks);
        let parent_clicks = Rc::clone(&self.parent_clicks);
        div()
            .id("parent")
            .size(px(100.))
            .on_click(move |_, _, _| parent_clicks.set(parent_clicks.get() + 1))
            .child(
                Button::new("button")
                    .label("Go")
                    .disabled(self.disabled)
                    .loading(self.loading)
                    .size_full()
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
            )
    }
}

/// Clicks a button in the given state and returns its clicks and its parent's.
fn click(cx: &mut TestAppContext, disabled: bool, loading: bool) -> (usize, usize) {
    cx.update(|cx| {
        gpui::base::GlobalState::init(cx);
        cx.set_global(quilt_swatch::Theme::dark());
    });
    let clicks = Rc::new(Cell::new(0));
    let parent_clicks = Rc::new(Cell::new(0));
    let (_, cx) = cx.add_window_view({
        let (clicks, parent_clicks) = (Rc::clone(&clicks), Rc::clone(&parent_clicks));
        move |_, _| Harness {
            disabled,
            loading,
            clicks,
            parent_clicks,
        }
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());
    (clicks.get(), parent_clicks.get())
}

#[gpui::test]
fn an_enabled_button_acts_on_a_click(cx: &mut TestAppContext) {
    assert_eq!(click(cx, false, false).0, 1);
}

#[gpui::test]
fn a_disabled_button_ignores_a_click_and_keeps_it(cx: &mut TestAppContext) {
    assert_eq!(click(cx, true, false), (0, 0));
}

#[gpui::test]
fn a_loading_button_ignores_a_click_and_keeps_it(cx: &mut TestAppContext) {
    assert_eq!(click(cx, false, true), (0, 0));
}
