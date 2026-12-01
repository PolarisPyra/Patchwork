//! The app's menu sliding in from the left and back out. A button sets it off, or a swipe holds
//! it at the finger and lets it go.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::ease_out;

/// How long the menu takes to slide open or shut when nothing flung it.
const LENGTH: Duration = Duration::from_millis(240);
/// The quickest a flung menu lands, so a hard flick still shows it slide.
const QUICKEST: Duration = Duration::from_millis(120);
/// The slowest a flung menu lands.
const SLOWEST: Duration = Duration::from_millis(300);
/// The menu's widest, on a tablet.
const MAX_WIDTH: f32 = 340.;
/// The share of the window the menu covers on a phone, leaving a strip of the page showing.
const SHARE: f32 = 0.85;

/// How wide the menu stands in a window `width` wide.
pub(crate) fn reach(width: f32) -> f32 {
    (width * SHARE).min(MAX_WIDTH)
}

/// The menu easing from one place to another.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Settle {
    from: f32,
    to: f32,
    start: Instant,
    length: Duration,
}

impl Settle {
    /// How far through the easing `now` is, from 0 to 1.
    fn progress(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.start).as_secs_f32() / self.length.as_secs_f32()
    }

    /// Where the menu stands at `now`.
    fn at(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * ease_out(self.progress(now))
    }
}

#[derive(Debug, Default)]
struct State {
    /// How far the menu stands out from the left edge, from 0, shut, to its width, open.
    offset: f32,
    settle: Option<Settle>,
}

impl State {
    /// Sets the menu off for `to` from wherever it stands at `now`, taking `length`.
    fn settle_to(&mut self, to: f32, length: Duration, now: Instant) {
        if let Some(settle) = self.settle.take() {
            self.offset = settle.at(now);
        }
        self.settle = Some(Settle {
            from: self.offset,
            to,
            start: now,
            length,
        });
    }
}

/// The app's menu's slide.
#[derive(Debug, Clone, Default)]
pub(crate) struct DrawerSlide(Rc<RefCell<State>>);

impl DrawerSlide {
    /// Slides the menu open in a window `width` wide.
    pub(crate) fn open(&self, width: f32) {
        self.0
            .borrow_mut()
            .settle_to(reach(width), LENGTH, Instant::now());
    }

    /// Slides the menu shut.
    pub(crate) fn close(&self) {
        if self.is_open() {
            self.0.borrow_mut().settle_to(0., LENGTH, Instant::now());
        }
    }

    /// Holds the menu `offset` out, where a finger has it, stopping any slide.
    pub(crate) fn hold(&self, offset: f32) {
        let mut state = self.0.borrow_mut();
        state.settle = None;
        state.offset = offset.max(0.);
    }

    /// Lets the menu go from where a finger held it, open in a window `width` wide or shut, as it
    /// was moving at `speed` pixels a second, rightward positive. It lands at the finger's speed.
    pub(crate) fn let_go(&self, open: bool, width: f32, speed: f32) {
        let mut state = self.0.borrow_mut();
        let to = if open { reach(width) } else { 0. };
        let length = landing(to - state.offset, speed);
        state.settle_to(to, length, Instant::now());
    }

    /// Whether the menu shows, or is on its way open.
    pub(crate) fn is_open(&self) -> bool {
        let state = self.0.borrow();
        state.offset > 0. || state.settle.is_some_and(|s| s.to > 0.)
    }

    /// How far the menu stands out at `now`, and whether it is still moving.
    pub(crate) fn frame(&self, now: Instant) -> (f32, bool) {
        let mut state = self.0.borrow_mut();
        let Some(settle) = state.settle else {
            return (state.offset, false);
        };
        if settle.progress(now) < 1. {
            state.offset = settle.at(now);
            return (state.offset, true);
        }
        state.settle = None;
        state.offset = settle.to;
        (state.offset, false)
    }
}

/// How long the menu takes to go `distance`, rightward positive, let go by a finger moving at
/// `speed`: as long as the easing takes to start off at the finger's speed when it was moving
/// that way, within bounds, and the usual time when it was not.
fn landing(distance: f32, speed: f32) -> Duration {
    if distance * speed <= 0. || speed.abs() < 1. {
        return LENGTH;
    }
    // A cubic ease-out starts at three times its average speed.
    let seconds = 3. * distance.abs() / speed.abs();
    Duration::from_secs_f32(seconds).clamp(QUICKEST, SLOWEST)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{DrawerSlide, LENGTH, QUICKEST, SLOWEST, landing, reach};

    const WIDTH: f32 = 400.;

    fn settled(slide: &DrawerSlide) -> f32 {
        slide.frame(Instant::now() + Duration::from_secs(1)).0
    }

    #[test]
    fn the_menu_covers_most_of_a_phone_and_stops_growing_on_a_tablet() {
        assert_eq!(reach(400.), 340.);
        assert_eq!(reach(300.), 255.);
        assert_eq!(reach(1000.), 340.);
    }

    #[test]
    fn open_slides_out_and_close_slides_back() {
        let slide = DrawerSlide::default();
        slide.open(WIDTH);
        assert!(slide.is_open());
        assert!(slide.frame(Instant::now()).1);
        assert_eq!(settled(&slide), reach(WIDTH));
        slide.close();
        assert!(slide.frame(Instant::now()).1);
        assert_eq!(settled(&slide), 0.);
        assert!(!slide.is_open());
    }

    #[test]
    fn a_shut_menu_stays_shut_when_closed() {
        let slide = DrawerSlide::default();
        slide.close();
        assert_eq!(slide.frame(Instant::now()), (0., false));
    }

    #[test]
    fn a_held_menu_stands_at_the_finger_and_lands_where_it_is_let_go() {
        let slide = DrawerSlide::default();
        slide.hold(120.);
        assert_eq!(slide.frame(Instant::now()), (120., false));
        slide.let_go(true, WIDTH, 800.);
        assert_eq!(settled(&slide), reach(WIDTH));
        slide.hold(200.);
        slide.let_go(false, WIDTH, 0.);
        assert_eq!(settled(&slide), 0.);
        assert!(!slide.is_open());
    }

    #[test]
    fn a_flung_menu_lands_at_the_fingers_speed() {
        assert_eq!(landing(300., 0.), LENGTH);
        assert_eq!(landing(300., -2000.), LENGTH);
        assert_eq!(landing(300., 100_000.), QUICKEST);
        assert_eq!(landing(300., 400.), SLOWEST);
        assert!(
            landing(300., 4500.).abs_diff(Duration::from_millis(200)) < Duration::from_millis(1)
        );
    }
}
