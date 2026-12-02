//! A page sliding in from the right when pushed or sliding off to the right as the app goes back,
//! with the page underneath shifting with parallax and dimming/brightening beneath it.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::fast_out_slow_in;

/// How long a page takes to push in or slide off, matching Claude Android's Push transition.
const LENGTH: Duration = Duration::from_millis(280);
/// How far the page underneath stands to the left when covered, as a share of its width, so it
/// glides with subtle parallax during push and pop.
pub(crate) const PARALLAX: f32 = 0.3;

/// What a frame of the slide shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Frame {
    /// The page stands `offset` pixels right of home; `moving` while it slides.
    At { offset: f32, moving: bool },
    /// The page has slid off: go back now.
    Gone,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Motion {
    /// Sliding in from the right (`pos`: `from` -> `0.0`).
    Enter {
        from: f32,
        start: Instant,
        length: Duration,
    },
    /// Sliding off to the right (`pos`: `from` -> `1.0`).
    Leave {
        from: f32,
        start: Instant,
        length: Duration,
    },
}

#[derive(Debug, Default)]
struct State {
    /// Normalized position right of home (`0.0` = settled home, `1.0` = offscreen right).
    pos: f32,
    motion: Option<Motion>,
}

impl State {
    fn sample_pos(&self, now: Instant) -> f32 {
        match self.motion {
            Some(Motion::Enter {
                from,
                start,
                length,
            }) => {
                let x = now.saturating_duration_since(start).as_secs_f32() / length.as_secs_f32();
                if x < 1. {
                    from * (1. - fast_out_slow_in(x))
                } else {
                    0.
                }
            }
            Some(Motion::Leave {
                from,
                start,
                length,
            }) => {
                let x = now.saturating_duration_since(start).as_secs_f32() / length.as_secs_f32();
                if x < 1. {
                    from + (1. - from) * fast_out_slow_in(x)
                } else {
                    1.
                }
            }
            None => self.pos,
        }
    }
}

fn scaled_length(distance: f32) -> Duration {
    LENGTH.mul_f32(distance.clamp(0.35, 1.))
}

/// The shown page's horizontal push/pop slide.
#[derive(Debug, Clone, Default)]
pub(crate) struct PageSlide(Rc<RefCell<State>>);

impl PageSlide {
    /// Slides a newly pushed page in from the right edge (`+width -> 0`).
    pub(crate) fn enter(&self) {
        let mut state = self.0.borrow_mut();
        state.pos = 1.;
        state.motion = Some(Motion::Enter {
            from: 1.,
            start: Instant::now(),
            length: LENGTH,
        });
    }

    pub(crate) fn hold(&self, progress: f32) {
        let mut state = self.0.borrow_mut();
        state.pos = progress.clamp(0., 1.);
        state.motion = None;
    }

    pub(crate) fn cancel(&self) {
        let mut state = self.0.borrow_mut();
        let now = Instant::now();
        let from = state.sample_pos(now);
        if from <= 0. {
            *state = State::default();
            return;
        }
        state.pos = from;
        state.motion = Some(Motion::Enter {
            from,
            start: now,
            length: scaled_length(from),
        });
    }

    /// Slides the page off to the right from wherever it currently stands.
    pub(crate) fn leave(&self) {
        let mut state = self.0.borrow_mut();
        if matches!(state.motion, Some(Motion::Leave { .. })) {
            return;
        }
        let now = Instant::now();
        let from = state.sample_pos(now);
        state.pos = from;
        state.motion = Some(Motion::Leave {
            from,
            start: now,
            length: scaled_length(1. - from),
        });
    }

    /// Resets the slide immediately to home, as when switching root screens with no history.
    pub(crate) fn reset(&self) {
        *self.0.borrow_mut() = State::default();
    }

    /// Where the page stands at `now`, on a page `width` wide. Once it has slid off, the slide
    /// starts over, so the page shown next stands home.
    pub(crate) fn frame(&self, now: Instant, width: f32) -> Frame {
        let mut state = self.0.borrow_mut();
        match state.motion {
            Some(Motion::Enter {
                from,
                start,
                length,
            }) => {
                let x = now.saturating_duration_since(start).as_secs_f32() / length.as_secs_f32();
                if x < 1. {
                    state.pos = from * (1. - fast_out_slow_in(x));
                    Frame::At {
                        offset: state.pos * width,
                        moving: true,
                    }
                } else {
                    *state = State::default();
                    Frame::At {
                        offset: 0.,
                        moving: false,
                    }
                }
            }
            Some(Motion::Leave {
                from,
                start,
                length,
            }) => {
                let x = now.saturating_duration_since(start).as_secs_f32() / length.as_secs_f32();
                if x < 1. {
                    state.pos = from + (1. - from) * fast_out_slow_in(x);
                    Frame::At {
                        offset: state.pos * width,
                        moving: true,
                    }
                } else {
                    *state = State::default();
                    Frame::Gone
                }
            }
            None => Frame::At {
                offset: state.pos * width,
                moving: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Frame, LENGTH, PageSlide};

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
    fn entering_slides_the_page_in_from_the_right_and_settles_home() {
        let slide = PageSlide::default();
        slide.enter();
        let now = Instant::now();
        let start = slide.frame(now, WIDTH);
        assert!(matches!(
            start,
            Frame::At { offset, moving: true } if offset > WIDTH * 0.9
        ));
        let mid = slide.frame(now + LENGTH / 2, WIDTH);
        assert!(matches!(
            mid,
            Frame::At { offset, moving: true } if offset > 0. && offset < WIDTH * 0.5
        ));
        assert_eq!(
            slide.frame(now + LENGTH + Duration::from_millis(10), WIDTH),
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

    #[test]
    fn leaving_mid_enter_reverses_from_current_offset() {
        let slide = PageSlide::default();
        slide.enter();
        std::thread::sleep(Duration::from_millis(60));
        let mid_before = match slide.frame(Instant::now(), WIDTH) {
            Frame::At { offset, .. } => offset,
            Frame::Gone => panic!("should still be entering"),
        };
        slide.leave();
        let rev_start = match slide.frame(Instant::now(), WIDTH) {
            Frame::At { offset, moving } => {
                assert!(moving);
                offset
            }
            Frame::Gone => panic!("should be reversing out"),
        };
        assert!((rev_start - mid_before).abs() < 30.);
        assert_eq!(
            slide.frame(Instant::now() + Duration::from_secs(1), WIDTH),
            Frame::Gone
        );
    }

    #[test]
    fn holding_scrubs_and_cancel_returns_home_while_leave_finishes_from_progress() {
        let slide = PageSlide::default();
        slide.hold(0.4);
        assert_eq!(
            slide.frame(Instant::now(), WIDTH),
            Frame::At {
                offset: WIDTH * 0.4,
                moving: false,
            }
        );
        slide.cancel();
        let now = Instant::now();
        assert!(matches!(
            slide.frame(now, WIDTH),
            Frame::At { offset, moving: true } if offset > 0. && offset <= WIDTH * 0.4
        ));
        assert_eq!(
            slide.frame(now + Duration::from_secs(1), WIDTH),
            Frame::At {
                offset: 0.,
                moving: false,
            }
        );
        slide.hold(0.5);
        slide.leave();
        let now = Instant::now();
        assert!(matches!(
            slide.frame(now, WIDTH),
            Frame::At { offset, moving: true } if offset >= WIDTH * 0.5
        ));
        assert_eq!(
            slide.frame(now + Duration::from_secs(1), WIDTH),
            Frame::Gone
        );
    }
}
