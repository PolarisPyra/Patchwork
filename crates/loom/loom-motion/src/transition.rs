//! A page sliding in from the right when pushed or sliding off to the right as the app goes back,
//! with the page underneath shifting with parallax and dimming/brightening beneath it.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::standard;

/// How long a page takes to push in or slide off, matching Claude Android's Push transition.
const LENGTH: Duration = Duration::from_millis(280);
/// How far the page underneath stands to the left when covered, as a share of its width, so it
/// glides with subtle parallax during push and pop.
pub const PARALLAX: f32 = 0.3;

/// What a frame of the slide shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Frame {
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
                    from * (1. - standard(x))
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
                    from + (1. - from) * standard(x)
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
pub struct PageSlide(Rc<RefCell<State>>);

impl PageSlide {
    /// Slides a newly pushed page in from the right edge (`+width -> 0`).
    pub fn enter(&self) {
        let mut state = self.0.borrow_mut();
        state.pos = 1.;
        state.motion = Some(Motion::Enter {
            from: 1.,
            start: Instant::now(),
            length: LENGTH,
        });
    }

    pub fn hold(&self, progress: f32) {
        let mut state = self.0.borrow_mut();
        state.pos = progress.clamp(0., 1.);
        state.motion = None;
    }

    pub fn cancel(&self) {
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
    pub fn leave(&self) {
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
    pub fn reset(&self) {
        *self.0.borrow_mut() = State::default();
    }

    /// Where the page stands at `now`, on a page `width` wide. Once it has slid off, the slide
    /// starts over, so the page shown next stands home.
    #[must_use]
    pub fn frame(&self, now: Instant, width: f32) -> Frame {
        let mut state = self.0.borrow_mut();
        match state.motion {
            Some(Motion::Enter {
                from,
                start,
                length,
            }) => {
                let x = now.saturating_duration_since(start).as_secs_f32() / length.as_secs_f32();
                if x < 1. {
                    state.pos = from * (1. - standard(x));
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
                    state.pos = from + (1. - from) * standard(x);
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
