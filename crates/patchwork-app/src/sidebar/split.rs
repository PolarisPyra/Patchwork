//! The sidebar beside what the window shows, with the edge between them that resizes it.

use std::ops::Range;
use std::rc::Rc;

use quilt::split::{Split, ResizableState, ResizeHandleRenderer};
use gpui::{AnyElement, App, ClickEvent, Entity, Hsla, KeyDownEvent, Role, Window, div, prelude::*, px};

use crate::sidebar::{SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH};

/// How far an arrow key moves the sidebar's edge.
const STEP: f32 = 16.;

/// The widths the sidebar takes where `room` is the width it shares with what is beside it.
///
/// A narrow window gives the sidebar at most half the room so the main pane keeps the rest.
fn width_range(room: f32) -> Range<f32> {
    let half = (room / 2.).max(0.);
    let most = SIDEBAR_MAX.min(half);
    let least = SIDEBAR_MIN.min(most);
    least..most
}

/// The sidebar's width in `state`: the one it was dragged to, or the one it starts at.
///
/// A narrow window draws the sidebar narrower than this; the width comes back as it widens.
#[must_use]
pub fn sidebar_width(state: &ResizableState) -> f32 {
    f32::from(state.extent(px(SIDEBAR_WIDTH)))
}

/// Moves the sidebar's edge so the sidebar is `width` wide, as near as its limits allow.
fn set_width(state: &Entity<ResizableState>, width: f32, _window: &mut Window, cx: &mut App) {
    state.update(cx, |state, cx| {
        state.resize(px(width), cx);
    });
}

/// The divider with the rest of a splitter over it: focus, the arrow keys, and a double
/// click that gives the sidebar its first width back.
///
fn edge(state: &Entity<ResizableState>, room: f32, focused: Hsla) -> ResizeHandleRenderer {
    let state = state.clone();
    Rc::new(move |handle, _window, cx| {
        let line = patchwork_ui::divider(handle, state.read(cx).highlighted(), cx);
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

/// The sidebar, when one is shown, beside `main`, with a Quilt divider between them.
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
    flexible_min: f32,
    focused: Hsla,
) -> Split {
    let range = width_range(room);
    Split {
        state: state.clone(),
        leading: true,
        axis: gpui::Axis::Horizontal,
        initial: px(SIDEBAR_WIDTH),
        limits: px(range.start)..px(range.end),
        flexible_min: px(flexible_min),
        handle: edge(state, room, focused),
        fixed: sidebar,
        flexible: div()
            .flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .children(main)
            .into_any_element(),
    }
}
