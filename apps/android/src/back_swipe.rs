//! Going back with a finger: a pan rightward anywhere on a page pulls it off to the right, with
//! the page it was opened from showing under it, and lets go to go back or to settle home.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::TouchPhase;

/// How far rightward a finger travels before the page follows it, so a pan that wobbles as it
/// scrolls leaves the page where it is.
const SLOP: f32 = 32.;
/// How much of the page's width a pull has to pass to go back when let go.
const COMMIT: f32 = 0.35;
/// How far, in pixels, the last step of a pull has to go to fling the page off however far it
/// was pulled.
const FLING: f32 = 12.;
/// The least share of the page's width a fling has to have pulled.
const FLING_FROM: f32 = 0.1;
/// How long a page let go takes to slide off or back home.
const SETTLE: Duration = Duration::from_millis(240);
/// How far the page underneath stands to the left when the pull starts, as a share of its width,
/// so it slides in a little as the page above slides off.
pub(crate) const PARALLAX: f32 = 0.3;

/// What one step of a touch pan comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The pan is not a pull, and goes on to the page.
    Pass,
    /// The pan pulls the page, and the page under it keeps still.
    Take,
}

/// What a frame of a pull shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Frame {
    /// The page stands `offset` pixels right of home; `moving` while it settles.
    At { offset: f32, moving: bool },
    /// The page has slid off: go back now.
    Gone,
}

/// Where a finger on the page stands.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Gesture {
    /// A pan that has gone `sideways` so far, rightward positive, and may yet pull.
    Watching(f32),
    /// A pan that went another way first.
    Elsewhere,
    /// A finger pulls the page; `last` is its last step.
    Pulling { last: f32 },
    /// The finger let go of a pull; the fling after it is the pull's too.
    Coasting,
}

/// The page easing from one place to another.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Settle {
    from: f32,
    to: f32,
    start: Instant,
}

#[derive(Debug)]
struct Pull {
    offset: f32,
    gesture: Gesture,
    settle: Option<Settle>,
}

/// The pull of the shown page, which back-swipes it.
#[derive(Debug, Clone)]
pub(crate) struct BackSwipe(Rc<RefCell<Pull>>);

impl Default for BackSwipe {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Pull {
            offset: 0.,
            gesture: Gesture::Elsewhere,
            settle: None,
        })))
    }
}

impl BackSwipe {
    /// Takes one step of a touch pan over a page `width` wide: its `phase` and its sideways
    /// movement `dx`, rightward positive.
    pub(crate) fn pan(&self, phase: TouchPhase, dx: f32, width: f32) -> Step {
        let mut pull = self.0.borrow_mut();
        match (phase, pull.gesture) {
            (TouchPhase::Started, Gesture::Coasting) if pull.settle.is_some() => Step::Take,
            (TouchPhase::Started, _) => {
                pull.gesture = Gesture::Watching(0.);
                Step::Pass
            }
            (TouchPhase::Moved, Gesture::Watching(sideways)) => {
                if dx == 0. {
                    // gpui locks a pan to its first way: this one goes up or down.
                    pull.gesture = Gesture::Elsewhere;
                    return Step::Pass;
                }
                let sideways = sideways + dx;
                if sideways < 0. {
                    pull.gesture = Gesture::Elsewhere;
                    Step::Pass
                } else if sideways >= SLOP {
                    pull.gesture = Gesture::Pulling { last: dx };
                    pull.settle = None;
                    pull.offset = (sideways - SLOP).min(width);
                    Step::Take
                } else {
                    pull.gesture = Gesture::Watching(sideways);
                    Step::Pass
                }
            }
            (TouchPhase::Moved, Gesture::Pulling { .. }) => {
                pull.offset = (pull.offset + dx).clamp(0., width);
                pull.gesture = Gesture::Pulling { last: dx };
                Step::Take
            }
            (TouchPhase::Ended | TouchPhase::Cancelled, Gesture::Pulling { last }) => {
                let share = pull.offset / width.max(1.);
                let leave = phase == TouchPhase::Ended
                    && (share > COMMIT || last >= FLING && share > FLING_FROM);
                pull.settle_to(if leave { width } else { 0. });
                pull.gesture = Gesture::Coasting;
                Step::Take
            }
            (_, Gesture::Coasting) => Step::Take,
            (TouchPhase::Ended | TouchPhase::Cancelled, _) => {
                pull.gesture = Gesture::Elsewhere;
                Step::Pass
            }
            (TouchPhase::Moved, Gesture::Elsewhere) => Step::Pass,
        }
    }

    /// Slides the page off to the right from wherever it stands, as a back press does.
    pub(crate) fn leave(&self, width: f32) {
        let mut pull = self.0.borrow_mut();
        pull.settle_to(width);
    }

    /// Where the page stands at `now`, on a page `width` wide. Once it has slid off, the pull
    /// starts over, so the page shown next stands home.
    pub(crate) fn frame(&self, now: Instant, width: f32) -> Frame {
        let mut pull = self.0.borrow_mut();
        let Some(settle) = pull.settle else {
            return Frame::At {
                offset: pull.offset,
                moving: false,
            };
        };
        let x = now.duration_since(settle.start).as_secs_f32() / SETTLE.as_secs_f32();
        if x < 1. {
            pull.offset = settle.from + (settle.to - settle.from) * ease_out(x);
            return Frame::At {
                offset: pull.offset,
                moving: true,
            };
        }
        pull.settle = None;
        if settle.to > 0. && settle.to >= width {
            pull.offset = 0.;
            if pull.gesture == Gesture::Coasting {
                pull.gesture = Gesture::Elsewhere;
            }
            return Frame::Gone;
        }
        pull.offset = settle.to;
        Frame::At {
            offset: pull.offset,
            moving: false,
        }
    }
}

impl Pull {
    fn settle_to(&mut self, to: f32) {
        self.settle = Some(Settle {
            from: self.offset,
            to,
            start: Instant::now(),
        });
    }
}

/// A cubic ease-out over `x` from 0 to 1: fast at first, gentle as it lands.
fn ease_out(x: f32) -> f32 {
    1. - (1. - x.clamp(0., 1.)).powi(3)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui::TouchPhase;

    use super::{BackSwipe, Frame, SLOP, Step};

    const WIDTH: f32 = 400.;

    fn offset(swipe: &BackSwipe) -> f32 {
        swipe.0.borrow().offset
    }

    fn settled(swipe: &BackSwipe) -> Frame {
        swipe.frame(Instant::now() + Duration::from_secs(1), WIDTH)
    }

    #[test]
    fn a_pull_rightward_past_the_slop_moves_the_page_with_the_finger() {
        let swipe = BackSwipe::default();
        assert_eq!(swipe.pan(TouchPhase::Started, 0., WIDTH), Step::Pass);
        assert_eq!(swipe.pan(TouchPhase::Moved, 20., WIDTH), Step::Pass);
        assert_eq!(offset(&swipe), 0.);
        assert_eq!(swipe.pan(TouchPhase::Moved, 40., WIDTH), Step::Take);
        assert_eq!(offset(&swipe), 60. - SLOP);
        assert_eq!(swipe.pan(TouchPhase::Moved, 100., WIDTH), Step::Take);
        assert_eq!(offset(&swipe), 160. - SLOP);
    }

    #[test]
    fn let_go_past_a_third_goes_back_and_short_of_it_settles_home() {
        let swipe = BackSwipe::default();
        swipe.pan(TouchPhase::Started, 0., WIDTH);
        swipe.pan(TouchPhase::Moved, 200., WIDTH);
        swipe.pan(TouchPhase::Moved, 2., WIDTH);
        swipe.pan(TouchPhase::Ended, 0., WIDTH);
        assert_eq!(settled(&swipe), Frame::Gone);
        assert_eq!(offset(&swipe), 0.);

        swipe.pan(TouchPhase::Started, 0., WIDTH);
        swipe.pan(TouchPhase::Moved, 100., WIDTH);
        swipe.pan(TouchPhase::Moved, 2., WIDTH);
        swipe.pan(TouchPhase::Ended, 0., WIDTH);
        assert_eq!(
            settled(&swipe),
            Frame::At {
                offset: 0.,
                moving: false
            }
        );
    }

    #[test]
    fn a_quick_flick_goes_back_from_a_short_pull() {
        let swipe = BackSwipe::default();
        swipe.pan(TouchPhase::Started, 0., WIDTH);
        swipe.pan(TouchPhase::Moved, 60., WIDTH);
        swipe.pan(TouchPhase::Moved, 30., WIDTH);
        swipe.pan(TouchPhase::Ended, 0., WIDTH);
        assert_eq!(settled(&swipe), Frame::Gone);
    }

    #[test]
    fn a_pan_up_down_or_leftward_never_pulls() {
        let swipe = BackSwipe::default();
        swipe.pan(TouchPhase::Started, 0., WIDTH);
        assert_eq!(swipe.pan(TouchPhase::Moved, 0., WIDTH), Step::Pass);
        assert_eq!(swipe.pan(TouchPhase::Moved, 80., WIDTH), Step::Pass);
        swipe.pan(TouchPhase::Ended, 0., WIDTH);
        swipe.pan(TouchPhase::Started, 0., WIDTH);
        assert_eq!(swipe.pan(TouchPhase::Moved, -20., WIDTH), Step::Pass);
        assert_eq!(swipe.pan(TouchPhase::Moved, 120., WIDTH), Step::Pass);
        assert_eq!(offset(&swipe), 0.);
    }

    #[test]
    fn the_fling_after_a_pull_is_the_pulls() {
        let swipe = BackSwipe::default();
        swipe.pan(TouchPhase::Started, 0., WIDTH);
        swipe.pan(TouchPhase::Moved, 80., WIDTH);
        swipe.pan(TouchPhase::Ended, 0., WIDTH);
        assert_eq!(swipe.pan(TouchPhase::Moved, 30., WIDTH), Step::Take);
        assert_eq!(swipe.pan(TouchPhase::Ended, 0., WIDTH), Step::Take);
    }

    #[test]
    fn a_back_press_slides_the_page_off() {
        let swipe = BackSwipe::default();
        swipe.leave(WIDTH);
        assert!(matches!(
            swipe.frame(Instant::now(), WIDTH),
            Frame::At { moving: true, .. }
        ));
        assert_eq!(settled(&swipe), Frame::Gone);
    }
}
