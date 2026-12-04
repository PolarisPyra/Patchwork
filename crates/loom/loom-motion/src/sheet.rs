//! The app's menu sliding in from the left and back out. A button sets it off, or a swipe holds
//! it at the finger and lets it go.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::fling::Settle;
use crate::presets::{DURATION, STANDARD};
use crate::reduced_motion::AnimationScale;

/// The menu's widest, on a tablet.
const MAX_WIDTH: f32 = 340.;
/// The share of the window the menu covers on a phone, leaving a strip of the page showing.
const SHARE: f32 = 0.85;

/// How wide the menu stands in a window `width` wide.
#[must_use]
pub fn reach(width: f32) -> f32 {
    (width * SHARE).min(MAX_WIDTH)
}

/// How the menu covers a move.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Motion {
    /// The standard curve over a set time, when a button set it off.
    Timed(Duration),
    /// Carrying on at the speed a finger let it go with, then coming to rest.
    Carried(Settle),
}

/// The menu moving from one place to another.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Glide {
    from: f32,
    to: f32,
    start: Instant,
    motion: Motion,
}

impl Glide {
    fn length(&self) -> Duration {
        match self.motion {
            Motion::Timed(length) => length,
            Motion::Carried(settle) => settle.duration(),
        }
    }

    /// Whether the move is over at `now`.
    fn is_done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= self.length()
    }

    /// Where the menu stands at `now`.
    fn at(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start);
        match self.motion {
            Motion::Timed(length) => {
                let progress = elapsed.as_secs_f32() / length.as_secs_f32().max(f32::EPSILON);
                self.from + (self.to - self.from) * STANDARD.apply(progress)
            }
            Motion::Carried(settle) => self.from + settle.sample(elapsed).0,
        }
    }
}

#[derive(Debug, Default)]
struct State {
    /// How far the menu stands out from the left edge, from 0, shut, to its width, open.
    offset: f32,
    glide: Option<Glide>,
    scale: AnimationScale,
}

impl State {
    /// Stops any move where it stands at `now`.
    fn stop(&mut self, now: Instant) {
        if let Some(glide) = self.glide.take() {
            self.offset = glide.at(now);
        }
    }

    /// Sets the menu off from wherever it stands at `now` toward `to`, moving as `motion` of
    /// the distance says, or puts it there at once when animation is off.
    fn glide_to(&mut self, to: f32, now: Instant, motion: impl FnOnce(f32) -> Motion) {
        self.stop(now);
        if self.scale.is_off() {
            self.offset = to;
            return;
        }
        self.glide = Some(Glide {
            from: self.offset,
            to,
            start: now,
            motion: motion(to - self.offset),
        });
    }
}

/// The app's menu's slide.
#[derive(Debug, Clone, Default)]
pub struct DrawerSlide(Rc<RefCell<State>>);

impl DrawerSlide {
    /// Plays the menu's slides at the system's animation `scale`.
    pub fn set_scale(&self, scale: AnimationScale) {
        self.0.borrow_mut().scale = scale;
    }

    /// Slides the menu open in a window `width` wide.
    pub fn open(&self, width: f32) {
        self.slide_to(reach(width), Instant::now());
    }

    /// Slides the menu shut.
    pub fn close(&self) {
        if self.is_open() {
            self.slide_to(0., Instant::now());
        }
    }

    /// Slides the menu to `to` on the standard curve, from `now`.
    fn slide_to(&self, to: f32, now: Instant) {
        let mut state = self.0.borrow_mut();
        let length = state.scale.duration(DURATION);
        state.glide_to(to, now, |_| Motion::Timed(length));
    }

    /// Holds the menu `offset` out, where a finger has it, stopping any slide.
    pub fn hold(&self, offset: f32) {
        let mut state = self.0.borrow_mut();
        state.glide = None;
        state.offset = offset.max(0.);
    }

    /// Lets the menu go from where a finger held it, open in a window `width` wide or shut, as it
    /// was moving at `speed` dp a second, rightward positive. It carries on at that speed and
    /// comes to rest on its place.
    pub fn let_go(&self, open: bool, width: f32, speed: f32) {
        self.let_go_at(open, width, speed, Instant::now());
    }

    fn let_go_at(&self, open: bool, width: f32, speed: f32, now: Instant) {
        let to = if open { reach(width) } else { 0. };
        self.0.borrow_mut().glide_to(to, now, |distance| {
            Motion::Carried(Settle::new(distance, speed))
        });
    }

    /// Whether the menu shows, or is on its way open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        let state = self.0.borrow();
        state.offset > 0. || state.glide.is_some_and(|g| g.to > 0.)
    }

    /// How far the menu stands out at `now`, and whether it is still moving.
    #[must_use]
    pub fn frame(&self, now: Instant) -> (f32, bool) {
        let mut state = self.0.borrow_mut();
        let Some(glide) = state.glide else {
            return (state.offset, false);
        };
        if !glide.is_done(now) {
            state.offset = glide.at(now);
            return (state.offset, true);
        }
        state.glide = None;
        state.offset = glide.to;
        (state.offset, false)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{DrawerSlide, reach};
    use crate::reduced_motion::AnimationScale;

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
        let start = Instant::now();
        let slide = DrawerSlide::default();
        slide.hold(120.);
        slide.let_go_at(true, WIDTH, 2000., start);
        let (early, moving) = slide.frame(start + Duration::from_millis(8));
        assert!(moving && (early - 136.).abs() < 1.5, "{early}");
        assert_eq!(slide.frame(start + Duration::from_secs(1)), (340., false));
        slide.hold(120.);
        slide.let_go_at(true, WIDTH, 0., start);
        let braking = (2. * 220. / 2000_f32).sqrt();
        assert!(
            slide
                .frame(start + Duration::from_secs_f32(braking * 0.99))
                .1
        );
        assert_eq!(
            slide.frame(start + Duration::from_secs_f32(braking * 1.01)),
            (340., false)
        );
    }

    #[test]
    fn the_animation_scale_stretches_a_slide_and_zero_jumps_it() {
        let start = Instant::now();
        let slide = DrawerSlide::default();
        slide.set_scale(AnimationScale::new(2., 1.));
        slide.slide_to(340., start);
        assert!(slide.frame(start + Duration::from_millis(500)).1);
        assert_eq!(
            slide.frame(start + Duration::from_millis(600)),
            (340., false)
        );
        slide.set_scale(AnimationScale::new(0., 1.));
        slide.close();
        assert_eq!(slide.frame(Instant::now()), (0., false));
        slide.hold(100.);
        slide.let_go(true, WIDTH, 500.);
        assert_eq!(slide.frame(Instant::now()), (340., false));
    }
}
