//! A page sliding off to the right as the app goes back, with the page it was opened from sliding
//! in under it.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::ease_out;

/// How long a page takes to slide off.
const LENGTH: Duration = Duration::from_millis(240);
/// How far the page underneath stands to the left when the slide starts, as a share of its width,
/// so it slides in a little as the page above slides off.
pub(crate) const PARALLAX: f32 = 0.3;

/// What a frame of the slide shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Frame {
    /// The page stands `offset` pixels right of home; `moving` while it slides.
    At { offset: f32, moving: bool },
    /// The page has slid off: go back now.
    Gone,
}

#[derive(Debug, Default)]
struct State {
    offset: f32,
    /// Where the slide set out from and when, while it runs.
    from: Option<(f32, Instant)>,
}

/// The shown page's slide off to the right.
#[derive(Debug, Clone, Default)]
pub(crate) struct PageSlide(Rc<RefCell<State>>);

impl PageSlide {
    /// Slides the page off to the right from wherever it stands.
    pub(crate) fn leave(&self) {
        let mut state = self.0.borrow_mut();
        state.from = Some((state.offset, Instant::now()));
    }

    /// Where the page stands at `now`, on a page `width` wide. Once it has slid off, the slide
    /// starts over, so the page shown next stands home.
    pub(crate) fn frame(&self, now: Instant, width: f32) -> Frame {
        let mut state = self.0.borrow_mut();
        let Some((from, start)) = state.from else {
            return Frame::At {
                offset: state.offset,
                moving: false,
            };
        };
        let x = now.saturating_duration_since(start).as_secs_f32() / LENGTH.as_secs_f32();
        if x < 1. {
            state.offset = from + (width - from) * ease_out(x);
            return Frame::At {
                offset: state.offset,
                moving: true,
            };
        }
        *state = State::default();
        Frame::Gone
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Frame, PageSlide};

    const WIDTH: f32 = 400.;

    #[test]
    fn a_page_at_rest_stands_home() {
        let slide = PageSlide::default();
        assert_eq!(
            slide.frame(Instant::now(), WIDTH),
            Frame::At {
                offset: 0.,
                moving: false
            }
        );
    }

    #[test]
    fn leaving_slides_the_page_off_and_the_next_one_stands_home() {
        let slide = PageSlide::default();
        slide.leave();
        assert!(matches!(
            slide.frame(Instant::now(), WIDTH),
            Frame::At { moving: true, .. }
        ));
        assert_eq!(
            slide.frame(Instant::now() + Duration::from_secs(1), WIDTH),
            Frame::Gone
        );
        assert!(matches!(
            slide.frame(Instant::now() + Duration::from_secs(2), WIDTH),
            Frame::At { offset, moving: false } if offset == 0.
        ));
    }
}
