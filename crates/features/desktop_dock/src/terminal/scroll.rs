//! Where the active shell's view sits in the lines it keeps, as gpui-kit's scrollbar reads it.

// Rust guideline compliant 2026-11-29

use std::cell::Cell;
use std::rc::Rc;

use gpui::base::ScrollbarHandle;
use gpui::{Bounds, Pixels, Point, Size, point, px, size};

/// The terminal's place in its kept lines, for gpui-kit's scrollbar to show and to move.
///
/// The screen is drawn as rows of text rather than in a scroll area, so nothing in GPUI knows
/// how long it is. This reports the length from the count of lines the screen keeps, which is
/// exact, and takes the offset a drag of the thumb asks for as a count of lines scrolled back.
/// The panel gives that count to the screen at its next draw, with [`TermScroll::take_moved`].
#[derive(Clone, Debug, Default)]
pub(crate) struct TermScroll(Rc<Cell<Place>>);

/// What the scrollbar is told, and what it asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    /// The screen's room in the window, as last laid out.
    viewport: Bounds<Pixels>,
    /// How many lines are kept above the screen.
    kept: usize,
    /// How many lines the view is scrolled back from the newest.
    back: usize,
    /// The height of a line.
    line_h: f32,
    /// The lines back the scrollbar asked for, until the screen has them.
    moved: Option<usize>,
}

impl TermScroll {
    /// Records the screen's room in the window.
    pub(crate) fn set_viewport(&self, viewport: Bounds<Pixels>) {
        self.0.set(Place {
            viewport,
            ..self.0.get()
        });
    }

    /// Records the screen as drawn: `kept` lines above it, the view `back` lines from the newest.
    ///
    /// A screen that keeps no lines, as a full-screen program's, has nothing to scroll, so no
    /// scrollbar shows for it.
    pub(crate) fn show(&self, kept: usize, back: usize, line_h: f32) {
        self.0.set(Place {
            kept,
            back: back.min(kept),
            line_h,
            ..self.0.get()
        });
    }

    /// The lines back the scrollbar asked for since the last call, if it asked.
    pub(crate) fn take_moved(&self) -> Option<usize> {
        let mut place = self.0.get();
        let moved = place.moved.take();
        self.0.set(place);
        moved
    }
}

impl ScrollbarHandle for TermScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.get().viewport
    }

    fn offset(&self) -> Point<Pixels> {
        let place = self.0.get();
        // A scroll offset is how far the content is moved up, so it is negative.
        point(
            px(0.),
            px(-((place.kept - place.back) as f32) * place.line_h),
        )
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut place = self.0.get();
        if place.line_h <= 0. {
            return;
        }
        // The view moves by whole lines; the nearest one is the line the thumb is at.
        let top = (-f32::from(offset.y) / place.line_h)
            .round()
            .clamp(0., place.kept as f32) as usize;
        place.back = place.kept - top;
        place.moved = Some(place.back);
        self.0.set(place);
    }

    fn content_size(&self) -> Size<Pixels> {
        let place = self.0.get();
        // The kept lines above the screen, then the screen. The screen counts as the room it has
        // rather than its rows, so the view can scroll by the kept lines and no further.
        size(
            place.viewport.size.width,
            place.viewport.size.height + px(place.kept as f32 * place.line_h),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui::component::scroll::{ScrollableElement as _, ScrollbarMode};
    use gpui::{Modifiers, MouseButton, TestAppContext, Window, bounds, canvas, div, prelude::*};

    use super::*;

    /// A screen as the panel draws it: its room measured, under gpui-kit's scrollbar.
    struct Screen(TermScroll);

    impl Render for Screen {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let scroll = self.0.clone();
            div()
                .relative()
                .size(px(200.))
                .child(
                    canvas(
                        move |bounds, _, _| scroll.set_viewport(bounds),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .size_full(),
                )
                .vertical_scrollbar(&self.0)
        }
    }

    #[gpui::test]
    fn dragging_the_thumb_to_the_top_scrolls_to_the_oldest_line(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            gpui::component::Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
        });
        let scroll = TermScroll::default();
        // 50 lines of 20 above a screen of 200: the thumb is at the track's end.
        scroll.show(50, 0, 20.);
        let (_, cx) = cx.add_window_view({
            let scroll = scroll.clone();
            move |_, _| Screen(scroll)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(scroll.viewport_bounds().size, size(px(200.), px(200.)));

        cx.simulate_mouse_down(
            point(px(195.), px(190.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_move(
            point(px(195.), px(0.)),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_up(
            point(px(195.), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );

        assert_eq!(scroll.offset(), point(px(0.), px(0.)));
        assert_eq!(scroll.take_moved(), Some(50));
    }

    /// A screen 200 high with lines 20 high, `kept` lines above it and the view `back` lines up.
    fn scroll(kept: usize, back: usize) -> TermScroll {
        let scroll = TermScroll::default();
        scroll.set_viewport(bounds(point(px(10.), px(30.)), size(px(400.), px(200.))));
        scroll.show(kept, back, 20.);
        scroll
    }

    #[test]
    fn the_content_is_the_kept_lines_and_the_screen() {
        let scroll = scroll(50, 0);
        assert_eq!(scroll.content_size(), size(px(400.), px(50. * 20. + 200.)));
        assert_eq!(
            scroll.viewport_bounds(),
            bounds(point(px(10.), px(30.)), size(px(400.), px(200.)))
        );
    }

    #[test]
    fn a_screen_that_keeps_no_lines_has_nothing_to_scroll() {
        let scroll = scroll(0, 0);
        assert_eq!(scroll.content_size(), scroll.viewport_bounds().size);
        assert_eq!(scroll.offset(), point(px(0.), px(0.)));
    }

    #[test]
    fn the_offset_is_the_lines_above_the_view() {
        // At the newest line every kept line is above the view; at the oldest, none.
        assert_eq!(scroll(50, 0).offset(), point(px(0.), px(-1000.)));
        assert_eq!(scroll(50, 20).offset(), point(px(0.), px(-600.)));
        assert_eq!(scroll(50, 50).offset(), point(px(0.), px(0.)));
    }

    #[test]
    fn the_end_of_the_scroll_is_the_newest_line() {
        let scroll = scroll(50, 0);
        let extent = scroll.content_size().height - scroll.viewport_bounds().size.height;
        assert_eq!(-scroll.offset().y, extent);
    }

    #[test]
    fn a_drag_scrolls_back_by_whole_lines() {
        let scroll = scroll(50, 0);
        assert_eq!(scroll.take_moved(), None);
        // 20.4 lines from the top is line 20, which is 30 lines back from the newest.
        scroll.set_offset(point(px(0.), px(-408.)));
        assert_eq!(scroll.offset(), point(px(0.), px(-400.)));
        assert_eq!(scroll.take_moved(), Some(30));
        assert_eq!(scroll.take_moved(), None);
    }

    #[test]
    fn a_drag_stops_at_either_end() {
        let scroll = scroll(50, 10);
        scroll.set_offset(point(px(0.), px(40.)));
        assert_eq!(scroll.take_moved(), Some(50));
        scroll.set_offset(point(px(0.), px(-5000.)));
        assert_eq!(scroll.take_moved(), Some(0));
        assert_eq!(scroll.offset(), point(px(0.), px(-1000.)));
    }

    #[test]
    fn a_drag_before_the_first_draw_is_dropped() {
        let scroll = TermScroll::default();
        scroll.set_offset(point(px(0.), px(-40.)));
        assert_eq!(scroll.take_moved(), None);
    }

    #[test]
    fn a_view_further_back_than_the_kept_lines_reads_as_the_oldest() {
        assert_eq!(scroll(5, 9).offset(), point(px(0.), px(0.)));
    }
}
