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
