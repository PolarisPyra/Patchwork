//! The sidebar beside what the window shows, with the edge between them that resizes it.

// Rust guideline compliant 2026-11-29

use std::ops::Range;
use std::rc::Rc;

use gpui::base::ResizeHandleRenderer;
use gpui::component::resizable::{
    ResizablePanelGroup, ResizableState, h_resizable, resizable_panel, resize_handle_appearance,
};
use gpui::{
    AnyElement, App, ClickEvent, Entity, Hsla, KeyDownEvent, Pixels, Role, Window, div, prelude::*,
    px,
};

use crate::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH};

/// How far an arrow key moves the sidebar's edge.
const STEP: f32 = 16.;

/// The widths the sidebar takes where `room` is the width it shares with what is beside it.
///
/// A narrow window gives the sidebar at most half the room, and never under 160, so the chat
/// keeps the rest.
fn width_range(room: f32) -> Range<f32> {
    let most = SIDEBAR_MAX.min((room / 2.).max(160.));
    SIDEBAR_MIN.min(most)..most
}

/// The sidebar's width in `state`: the one it was dragged to, or the one it starts at.
///
/// A narrow window draws the sidebar narrower than this; the width comes back as it widens.
#[must_use]
pub fn sidebar_width(state: &ResizableState) -> f32 {
    match state.sizes().first() {
        Some(width) if state.container_size() > px(0.) && *width > px(0.) => f32::from(*width),
        _ => SIDEBAR_WIDTH,
    }
}

/// Moves the sidebar's edge so the sidebar is `width` wide, as near as its limits allow.
fn set_width(state: &Entity<ResizableState>, width: f32, window: &mut Window, cx: &mut App) {
    state.update(cx, |state, cx| {
        state.resize_panel(0, px(width), window, cx);
    });
}

/// The kit's divider with the rest of a splitter over it: focus, the arrow keys, and a double
/// click that gives the sidebar its first width back.
///
/// The kit's group gives its divider the pointer's drag alone. What it draws there is the
/// caller's, so the layer that takes focus, the keys and the clicks is drawn with it, over the
/// same band.
fn edge(state: &Entity<ResizableState>, room: f32, focused: Hsla) -> ResizeHandleRenderer {
    let kit = resize_handle_appearance();
    let state = state.clone();
    Rc::new(move |handle, window, cx| {
        let line = kit(handle, window, cx)?;
        let range = width_range(room);
        let width = sidebar_width(state.read(cx)).clamp(range.start, range.end);
        let keys = div()
            .id("sidebar-resize")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-4.))
            .right(px(-4.))
            .role(Role::Splitter)
            .aria_orientation(gpui::Orientation::Vertical)
            .aria_label("Resize sidebar")
            .aria_numeric_value(f64::from(width))
            .aria_min_numeric_value(f64::from(range.start))
            .aria_max_numeric_value(f64::from(range.end))
            .tab_index(0)
            .focus_visible(move |s| s.bg(focused))
            .on_key_down({
                let state = state.clone();
                move |e: &KeyDownEvent, window, cx| {
                    let step = match e.keystroke.key.as_str() {
                        "left" => -STEP,
                        "right" => STEP,
                        _ => return,
                    };
                    set_width(&state, width + step, window, cx);
                }
            })
            .on_click({
                let state = state.clone();
                move |e: &ClickEvent, window, cx| {
                    if e.click_count() == 2 {
                        set_width(&state, SIDEBAR_WIDTH, window, cx);
                    }
                }
            });
        Some(
            div()
                .flex_none()
                .relative()
                .h_full()
                .w(px(1.))
                .child(line)
                .child(keys)
                .into_any_element(),
        )
    })
}

/// The sidebar, when one is shown, beside `main`, with the kit's divider between them.
///
/// `state` keeps the sidebar's width: it starts at [`SIDEBAR_WIDTH`], a drag or the arrow keys
/// move it between [`SIDEBAR_MIN`] and [`SIDEBAR_MAX`], and a double click on the edge puts it
/// back. The sidebar keeps its width as the window is resized and while it is hidden, and `main`
/// takes the rest of `room`, the width the two share. `focused` colors the edge while the
/// keyboard has it.
pub fn sidebar_split(
    state: &Entity<ResizableState>,
    sidebar: Option<AnyElement>,
    main: impl IntoIterator<Item = AnyElement>,
    room: f32,
    focused: Hsla,
) -> ResizablePanelGroup {
    let range = width_range(room);
    h_resizable("sidebar-split")
        .with_state(state)
        .with_handle_appearance(edge(state, room, focused))
        .child(
            resizable_panel()
                .size(px(SIDEBAR_WIDTH))
                .size_range(px(range.start)..px(range.end))
                .fixed()
                .visible(sidebar.is_some())
                .min_h_0()
                .children(sidebar),
        )
        .child(
            resizable_panel()
                .size_range(px(0.)..Pixels::MAX)
                .min_h_0()
                .children(main),
        )
}

#[cfg(test)]
mod tests {
    use gpui::component::resizable::ResizableState;
    use gpui::{
        Entity, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, Window, div,
        point, prelude::*, px, size,
    };

    use super::{sidebar_split, sidebar_width, width_range};
    use crate::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH};

    /// The width of what stands in for the activity bar.
    const BAR: f32 = 48.;
    /// The height of what stands in for the toolbar.
    const TOP: f32 = 30.;

    #[test]
    fn a_wide_window_allows_the_whole_range() {
        assert_eq!(width_range(1200.), SIDEBAR_MIN..SIDEBAR_MAX);
    }

    #[test]
    fn a_narrow_window_allows_half_the_room_and_never_under_160() {
        assert_eq!(width_range(700.), SIDEBAR_MIN..350.);
        assert_eq!(width_range(360.), 180.0..180.);
        assert_eq!(width_range(100.), 160.0..160.);
    }

    /// The window's frame as the workspace lays it out, without what the panels hold.
    struct Shell {
        state: Entity<ResizableState>,
        shown: bool,
    }

    impl Render for Shell {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let room = f32::from(window.viewport_size().width) - BAR;
            let sidebar = self.shown.then(|| {
                div()
                    .size_full()
                    .debug_selector(|| "sidebar".into())
                    .into_any_element()
            });
            let main = div()
                .flex_1()
                .min_w_0()
                .debug_selector(|| "main".into())
                .into_any_element();
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(div().h(px(TOP)).flex_none())
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(div().w(px(BAR)).flex_none())
                        .child(div().flex_1().min_w_0().child(sidebar_split(
                            &self.state,
                            sidebar,
                            [main],
                            room,
                            gpui::red(),
                        ))),
                )
        }
    }

    fn shell(width: f32, cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
        cx.update(gpui::init);
        let (view, cx) = cx.add_window_view(|_, cx| Shell {
            state: cx.new(|_| ResizableState::default()),
            shown: true,
        });
        cx.simulate_resize(size(px(width), px(600.)));
        frames(cx);
        (view, cx)
    }

    /// The test window draws a frame only when told to; the kit measures on one and settles on
    /// the next.
    fn frames(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    fn widths(cx: &mut VisualTestContext) -> (Pixels, Pixels) {
        let width = |cx: &mut VisualTestContext, name| {
            cx.debug_bounds(name)
                .expect("the panel is drawn")
                .size
                .width
        };
        (width(cx, "sidebar"), width(cx, "main"))
    }

    fn width_kept(view: &Entity<Shell>, cx: &mut VisualTestContext) -> f32 {
        let state = view.read_with(cx, |view, _| view.state.clone());
        state.read_with(cx, |state, _| sidebar_width(state))
    }

    fn drag(from: f32, to: f32, cx: &mut VisualTestContext) {
        let at = |x: f32| point(px(x), px(300.));
        let toward = if to > from { 10. } else { -10. };
        cx.simulate_mouse_down(at(from), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(from + toward), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(at(to), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at(to), MouseButton::Left, Modifiers::none());
        frames(cx);
    }

    #[gpui::test]
    fn the_sidebar_starts_at_its_width_and_fills_the_height(cx: &mut TestAppContext) {
        let (view, cx) = shell(1200., cx);
        assert_eq!(
            widths(cx),
            (px(SIDEBAR_WIDTH), px(1200. - BAR - SIDEBAR_WIDTH))
        );
        let sidebar = cx.debug_bounds("sidebar").expect("the panel is drawn");
        assert_eq!(sidebar.size.height, px(600. - TOP));
        assert_eq!(sidebar.origin, point(px(BAR), px(TOP)));
        let main = cx.debug_bounds("main").expect("the panel is drawn");
        assert_eq!(main.size.height, px(600. - TOP));
        assert_eq!(width_kept(&view, cx), SIDEBAR_WIDTH);
    }

    #[gpui::test]
    fn dragging_the_edge_stops_at_the_least_and_the_most(cx: &mut TestAppContext) {
        let (view, cx) = shell(1200., cx);
        drag(BAR + SIDEBAR_WIDTH, BAR + 360., cx);
        assert_eq!(widths(cx), (px(360.), px(1200. - BAR - 360.)));
        assert_eq!(width_kept(&view, cx), 360.);

        drag(BAR + 360., BAR + 900., cx);
        assert_eq!(widths(cx).0, px(SIDEBAR_MAX));

        drag(BAR + SIDEBAR_MAX, BAR + 20., cx);
        assert_eq!(widths(cx).0, px(SIDEBAR_MIN));
    }

    #[gpui::test]
    fn the_sidebar_keeps_its_width_as_the_window_grows(cx: &mut TestAppContext) {
        let (_, cx) = shell(1200., cx);
        drag(BAR + SIDEBAR_WIDTH, BAR + 360., cx);
        cx.simulate_resize(size(px(1600.), px(600.)));
        frames(cx);
        assert_eq!(widths(cx), (px(360.), px(1600. - BAR - 360.)));
    }

    #[gpui::test]
    fn a_narrow_window_halves_the_room_and_the_width_comes_back(cx: &mut TestAppContext) {
        let (view, cx) = shell(1200., cx);
        cx.simulate_resize(size(px(448.), px(600.)));
        frames(cx);
        assert_eq!(widths(cx), (px(200.), px(200.)));
        assert_eq!(
            width_kept(&view, cx),
            SIDEBAR_WIDTH,
            "the width set is kept"
        );

        cx.simulate_resize(size(px(1200.), px(600.)));
        frames(cx);
        assert_eq!(widths(cx).0, px(SIDEBAR_WIDTH));
    }

    #[gpui::test]
    fn the_arrow_keys_move_the_edge_and_a_double_click_resets_it(cx: &mut TestAppContext) {
        let (_, cx) = shell(1200., cx);
        let edge = point(px(BAR + SIDEBAR_WIDTH), px(300.));
        cx.simulate_click(edge, Modifiers::none());
        cx.simulate_keystrokes("right right");
        frames(cx);
        assert_eq!(widths(cx).0, px(SIDEBAR_WIDTH + 32.));
        cx.simulate_keystrokes("left");
        frames(cx);
        assert_eq!(widths(cx).0, px(SIDEBAR_WIDTH + 16.));

        let edge = point(px(BAR + SIDEBAR_WIDTH + 16.), px(300.));
        cx.simulate_event(gpui::MouseDownEvent {
            position: edge,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 2,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: edge,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 2,
        });
        frames(cx);
        assert_eq!(widths(cx).0, px(SIDEBAR_WIDTH));
    }

    #[gpui::test]
    fn a_hidden_sidebar_gives_its_room_away_and_returns_as_wide(cx: &mut TestAppContext) {
        let (view, cx) = shell(1200., cx);
        drag(BAR + SIDEBAR_WIDTH, BAR + 360., cx);

        view.update(cx, |view, cx| {
            view.shown = false;
            cx.notify();
        });
        frames(cx);
        let main = cx.debug_bounds("main").expect("the panel is drawn");
        assert_eq!(main.size.width, px(1200. - BAR));
        assert_eq!(main.origin.x, px(BAR));

        view.update(cx, |view, cx| {
            view.shown = true;
            cx.notify();
        });
        frames(cx);
        assert_eq!(widths(cx), (px(360.), px(1200. - BAR - 360.)));
    }
}
