//! Swipe a list row left to show its actions, such as Archive, Delete or Remove, at its right edge.
//!
//! A row follows the finger as it moves sideways, then settles open or shut with an ease, by how
//! far it went. One row is open at a time: a touch anywhere else, or a tap on the open row, shuts
//! it. A pan that starts up or down is the list's, and scrolls it as before.

// Rust guideline compliant 2026-10-09

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui::{
    AnyElement, App, DispatchPhase, Hsla, IntoElement, ParentElement as _, ScrollEvent,
    prelude::FluentBuilder as _, ScrollSource, SharedString, Styled as _, TouchPhase, Window,
    canvas, div, px,
};
use patchwork_design_theme::{Theme, fs_sm};

/// The width of one action behind a row.
const ACTION: f32 = 84.;
/// How long a row takes to settle open or shut.
const SETTLE: Duration = Duration::from_millis(220);
/// How much of a pull past fully open the row follows, so it gives a little and no more.
const PAST: f32 = 0.25;
/// How far sideways a finger travels before a row follows it, so a pan that wobbles while it
/// scrolls the list leaves the rows still.
const SLOP: f32 = 16.;
/// How much of its actions a drag has to show, or hide, for the row to go that way when let go.
const DECIDE: f32 = 0.35;
/// How much of the row a drag has to cross for a row with a full-swipe action to run it when let
/// go.
const FULL: f32 = 0.6;

/// What one action behind a row, or the row itself, does when tapped.
pub(crate) type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// What one step of a touch pan over a row comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The pan is the list's, and scrolls it.
    List,
    /// The pan moves the row, and the list keeps still.
    Row,
    /// The finger lifted where it came down, on a touch that caught the row's fling: a tap.
    Tap,
    /// The finger let go of a row swiped most of the way across: its full-swipe action runs.
    Full,
}

/// One action behind a row: its label, its fill and the color of its label, and what a tap on it
/// does.
pub(crate) struct Action {
    label: &'static str,
    /// The label it takes after a first tap, when the action asks to be confirmed.
    confirm: Option<&'static str>,
    fill: Hsla,
    ink: Hsla,
    /// Whether a swipe across most of the row runs it, as the action at the row's edge.
    full: bool,
    run: Run,
}

impl Action {
    /// Archive, in a bright grey, which runs on the first tap, or on a swipe across most of the
    /// row when it is the row's last action.
    pub(crate) fn archive(run: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self {
            full: true,
            ..Self::new(
                "Archive",
                (gpui::rgb(0x008e_8e93).into(), gpui::white()),
                run,
            )
        }
    }

    /// Restore, in a bright blue, which brings an archived item back on the first tap, or on a
    /// swipe across most of the row when it is the row's last action.
    pub(crate) fn restore(run: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self {
            full: true,
            ..Self::new(
                "Restore",
                (gpui::rgb(0x0000_7aff).into(), gpui::white()),
                run,
            )
        }
    }

    /// Remove, in a bright red, which takes an item out of Patchwork and leaves its files on
    /// disk. It runs on the first tap; `run` asks first, saying what stays.
    pub(crate) fn remove(run: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self::new(
            "Remove",
            (gpui::rgb(0x00ff_3b30).into(), gpui::white()),
            run,
        )
    }

    /// Delete, in a bright red, which asks again with "Confirm" before it runs, since it cannot
    /// be undone.
    pub(crate) fn delete(run: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        Self {
            confirm: Some("Confirm"),
            ..Self::new(
                "Delete",
                (gpui::rgb(0x00ff_3b30).into(), gpui::white()),
                run,
            )
        }
    }

    /// An action that runs on the first tap.
    fn new(
        label: &'static str,
        (fill, ink): (Hsla, Hsla),
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label,
            confirm: None,
            fill,
            ink,
            full: false,
            run: Rc::new(run),
        }
    }
}

/// Where a finger on the list stands.
#[derive(Debug, Clone, PartialEq)]
enum Gesture {
    /// No finger, or one that is the list's.
    Idle,
    /// A finger came down on `row` and has not moved yet. `caught` when it came down while
    /// the row's own fling still coasted: gpui then makes it a pan, never a tap, so the row
    /// takes it for one itself if it lifts without moving.
    /// `sideways` is how far it has gone sideways so far, rightward positive.
    Watching {
        row: SharedString,
        caught: bool,
        sideways: f32,
    },
    /// A finger moves `row` sideways; it was open `from` when the finger came down, and has
    /// moved `moved` since, leftward positive.
    Dragging {
        row: SharedString,
        from: f32,
        moved: f32,
    },
    /// The finger let go of a sideways pan; the fling after it is the row's too.
    Coasting,
}

/// A row easing from one opening to another.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Settle {
    from: f32,
    to: f32,
    start: Instant,
}

/// The swipe state of one list: which row is open, by how much, and the finger.
#[derive(Debug)]
struct State {
    /// The row that is open or opening, and how many pixels of its actions show.
    row: Option<SharedString>,
    offset: f32,
    /// How wide the row's actions are, from its last frame.
    width: f32,
    /// How far the open row can be swiped: its own width when its last action runs on a full
    /// swipe, else none.
    reach: f32,
    settle: Option<Settle>,
    gesture: Gesture,
    /// The row and action that asked to be confirmed.
    confirm: Option<(SharedString, usize)>,
}

/// The swipe state a list screen keeps for its rows.
#[derive(Debug, Clone)]
pub(crate) struct Swipes(Rc<RefCell<State>>);

impl Default for Swipes {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(State {
            row: None,
            offset: 0.,
            width: 0.,
            reach: 0.,
            settle: None,
            gesture: Gesture::Idle,
            confirm: None,
        })))
    }
}

impl Swipes {
    /// Shuts the open row, if one is open. Returns whether one was, so a tap that shut it does
    /// nothing else.
    pub(crate) fn shut(&self, window: &mut Window) -> bool {
        let mut state = self.0.borrow_mut();
        if state.row.is_none() || state.offset <= 0. && state.settle.is_none() {
            return false;
        }
        state.settle_to(0.);
        window.refresh();
        true
    }

    /// `content`, the row `key`, with `actions` behind it at its right edge, shown as the row is
    /// swiped left. A row with no actions is `content` as it is.
    ///
    /// `tap` is what a tap on the row does, the same as `content`'s own click. A touch that
    /// lands while the row's swipe still coasts never reaches that click, so the row runs it.
    #[expect(
        clippy::too_many_arguments,
        reason = "a row's parts and the frame it draws in"
    )]
    pub(crate) fn row(
        &self,
        key: impl Into<SharedString>,
        content: impl IntoElement,
        actions: Vec<Action>,
        tap: Run,
        t: &Theme,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        if actions.is_empty() {
            return content.into_any_element();
        }
        let key = key.into();
        let width = ACTION * actions.len() as f32;
        // Only the action at the row's edge runs on a full swipe.
        let full = actions
            .last()
            .filter(|action| action.full)
            .map(|action| Rc::clone(&action.run));
        let last = actions.len() - 1;
        let has_full = full.is_some();
        let offset = {
            let mut state = self.0.borrow_mut();
            if state.advance(Instant::now()) {
                window.request_animation_frame();
            }
            if state.row.as_ref() == Some(&key) {
                state.width = width;
                state.offset
            } else {
                0.
            }
        };
        let confirming = self
            .0
            .borrow()
            .confirm
            .as_ref()
            .filter(|(row, _)| *row == key)
            .map(|(_, ix)| *ix);
        let buttons = actions.into_iter().enumerate().map(|(ix, action)| {
            let asking = confirming == Some(ix);
            let label = if asking {
                action.confirm.unwrap_or(action.label)
            } else {
                action.label
            };
            let (swipes, row, run, confirm) = (
                self.clone(),
                key.clone(),
                action.run,
                action.confirm.is_some(),
            );
            Button::new(SharedString::from(format!("{key}.action:{ix}")))
                .custom(
                    ButtonCustomVariant::new(cx)
                        .color(action.fill)
                        .foreground(action.ink)
                        .hover(action.fill)
                        .active(action.fill.opacity(0.8)),
                )
                .rounded_none()
                .h_full()
                .when(has_full && ix == last, |button| {
                    button.flex_1().min_w(px(ACTION))
                })
                .when(!has_full || ix != last, |button| button.w(px(ACTION)))
                .text_size(px(fs_sm()))
                .label(label)
                .on_click(move |_, window, cx| {
                    if confirm && !asking {
                        swipes.0.borrow_mut().confirm = Some((row.clone(), ix));
                        window.refresh();
                        return;
                    }
                    let mut state = swipes.0.borrow_mut();
                    state.row = None;
                    state.offset = 0.;
                    state.settle = None;
                    state.confirm = None;
                    drop(state);
                    crate::tick(cx);
                    run(window, cx);
                })
        });
        let watcher = {
            let (swipes, key) = (self.clone(), key.clone());
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let (swipes, key, full) = (swipes.clone(), key.clone(), full.clone());
                    let reach = if full.is_some() {
                        f32::from(bounds.size.width)
                    } else {
                        0.
                    };
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture
                            || event.source != ScrollSource::Touch
                            || event.position.x < px(0.)
                            || event.position.y < px(0.)
                        {
                            return;
                        }
                        let inside = bounds.contains(&event.position);
                        let dx = f32::from(event.delta.pixel_delta(px(1.)).x);
                        let ended =
                            matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled);
                        match swipes.pan(&key, event.touch_phase, inside, dx, width, reach) {
                            Step::List => {}
                            Step::Row => {
                                if ended && crate::absorb_fling(cx) {
                                    swipes.0.borrow_mut().gesture = Gesture::Idle;
                                }
                                cx.stop_propagation();
                            }
                            Step::Full => {
                                if crate::absorb_fling(cx) {
                                    swipes.0.borrow_mut().gesture = Gesture::Idle;
                                }
                                cx.stop_propagation();
                                if let Some(run) = &full {
                                    crate::tick(cx);
                                    run(window, cx);
                                }
                            }
                            Step::Tap => {
                                crate::absorb_fling(cx);
                                cx.stop_propagation();
                                tap(window, cx);
                            }
                        }
                        window.refresh();
                    });
                },
            )
            .size_full()
        };
        div()
            .relative()
            .w_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(width.max(offset)))
                    .flex()
                    .children(buttons),
            )
            .child(
                div()
                    .relative()
                    .left(px(-offset))
                    .bg(t.bg_app)
                    .child(content),
            )
            .child(div().absolute().inset_0().child(watcher))
            .into_any_element()
    }

    /// Takes one step of a touch pan for row `key`, whose actions are `width` wide: its
    /// `phase`, whether it is `inside` the row, and its sideways movement `dx`, rightward
    /// positive. `reach` is the row's width when its last action runs on a full swipe, else 0.
    /// Returns what the step comes to: the list's, the row's, a tap, or a full swipe.
    fn pan(
        &self,
        key: &SharedString,
        phase: TouchPhase,
        inside: bool,
        dx: f32,
        width: f32,
        reach: f32,
    ) -> Step {
        let mut state = self.0.borrow_mut();
        match (phase, state.gesture.clone()) {
            (TouchPhase::Started, gesture) => {
                if inside {
                    // An ordinary tap sends no scroll at all; one that starts while the row
                    // coasts is the finger that caught its fling.
                    let caught = gesture == Gesture::Coasting;
                    state.gesture = Gesture::Watching {
                        row: key.clone(),
                        caught,
                        sideways: 0.,
                    };
                } else if state.row.as_ref() == Some(key) {
                    // A touch elsewhere shuts the open row.
                    state.settle_to(0.);
                    state.confirm = None;
                }
                Step::List
            }
            (
                TouchPhase::Moved,
                Gesture::Watching {
                    row,
                    caught,
                    sideways,
                },
            ) if row == *key => {
                let from = if state.row.as_ref() == Some(key) {
                    state.offset
                } else {
                    0.
                };
                let sideways = sideways + dx;
                if dx == 0. || from <= 0. && sideways > 0. {
                    // gpui locks a pan to its first way: this one goes up or down, the list's,
                    // or rightward over a shut row, which is going back.
                    state.gesture = Gesture::Idle;
                    return Step::List;
                }
                if sideways.abs() < SLOP {
                    state.gesture = Gesture::Watching {
                        row,
                        caught,
                        sideways,
                    };
                    return Step::List;
                }
                let dx = sideways - SLOP.copysign(sideways);
                state.row = Some(key.clone());
                state.width = width;
                state.reach = reach;
                state.settle = None;
                state.confirm = None;
                state.gesture = Gesture::Dragging {
                    row: key.clone(),
                    from,
                    moved: -dx,
                };
                state.offset = follow(from - dx, width, reach);
                Step::Row
            }
            (TouchPhase::Moved, Gesture::Dragging { row, from, moved }) if row == *key => {
                let moved = moved - dx;
                state.gesture = Gesture::Dragging {
                    row: row.clone(),
                    from,
                    moved,
                };
                state.offset = follow(from + moved, width, state.reach);
                Step::Row
            }
            (TouchPhase::Ended | TouchPhase::Cancelled, Gesture::Dragging { row, moved, .. })
                if row == *key =>
            {
                state.gesture = Gesture::Coasting;
                if state.reach > width && state.offset >= state.reach * FULL {
                    // The row's action runs, and the row shuts behind it.
                    state.row = None;
                    state.offset = 0.;
                    state.settle = None;
                    state.confirm = None;
                    return Step::Full;
                }
                let to = rest(state.offset, width, moved < 0.);
                state.settle_to(to);
                Step::Row
            }
            (TouchPhase::Ended | TouchPhase::Cancelled, Gesture::Watching { row, caught, .. })
                if row == *key =>
            {
                state.gesture = Gesture::Idle;
                if caught && phase == TouchPhase::Ended {
                    Step::Tap
                } else {
                    Step::List
                }
            }
            (_, Gesture::Coasting) if inside => Step::Row,
            _ => Step::List,
        }
    }
}

impl State {
    /// Eases the row from where it stands to `to`.
    fn settle_to(&mut self, to: f32) {
        self.settle = Some(Settle {
            from: self.offset,
            to,
            start: Instant::now(),
        });
    }

    /// Moves a settling row to where it stands at `now`. Returns whether it is still moving.
    fn advance(&mut self, now: Instant) -> bool {
        let Some(settle) = self.settle else {
            return false;
        };
        let x = now.duration_since(settle.start).as_secs_f32() / SETTLE.as_secs_f32();
        if x >= 1. {
            self.offset = settle.to;
            self.settle = None;
            if settle.to <= 0. {
                self.row = None;
                self.confirm = None;
            }
            return false;
        }
        self.offset = settle.from + (settle.to - settle.from) * ease_out(x);
        true
    }
}

/// How far a row dragged to `wanted` opens, for actions `width` wide: as far as the finger
/// goes up to fully open, then a little past it, or on to `reach` when the row has a
/// full-swipe action, and never the other way.
fn follow(wanted: f32, width: f32, reach: f32) -> f32 {
    if wanted <= 0. {
        0.
    } else if wanted <= width {
        wanted
    } else if reach > width {
        wanted.min(reach)
    } else {
        width + (wanted - width) * PAST
    }
}

/// Where a row let go at `offset` comes to rest, after a drag that was `closing` it: it goes the
/// way the finger went once the finger has taken it past [`DECIDE`] of its actions.
fn rest(offset: f32, width: f32, closing: bool) -> f32 {
    let open = if closing {
        offset > width * (1. - DECIDE)
    } else {
        offset > width * DECIDE
    };
    if open { width } else { 0. }
}

/// A cubic ease-out over `x` from 0 to 1: fast at first, gentle as it lands.
fn ease_out(x: f32) -> f32 {
    1. - (1. - x.clamp(0., 1.)).powi(3)
}

#[cfg(test)]
mod tests {
    use super::{Gesture, Step, Swipes, ease_out, follow, rest};
    use gpui::{SharedString, TouchPhase};

    #[test]
    fn a_row_follows_the_finger_and_gives_only_a_little_past_open() {
        assert_eq!(follow(-20., 168., 0.), 0.);
        assert_eq!(follow(100., 168., 0.), 100.);
        assert_eq!(follow(168. + 40., 168., 0.), 178.);
    }

    #[test]
    fn a_row_with_a_full_swipe_action_follows_the_finger_to_its_edge() {
        assert_eq!(follow(300., 168., 400.), 300.);
        assert_eq!(follow(500., 168., 400.), 400.);
    }

    #[test]
    fn a_swipe_across_most_of_the_row_runs_its_full_action() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 400.);
        swipes.pan(&row, TouchPhase::Moved, true, -40., 168., 400.);
        swipes.pan(&row, TouchPhase::Moved, true, -280., 168., 400.);
        assert_eq!(
            swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 400.),
            Step::Full
        );
        let state = swipes.0.borrow();
        assert_eq!(state.row, None);
        assert_eq!(state.offset, 0.);
    }

    #[test]
    fn a_swipe_short_of_the_full_line_only_opens_the_row() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 400.);
        swipes.pan(&row, TouchPhase::Moved, true, -40., 168., 400.);
        swipes.pan(&row, TouchPhase::Moved, true, -150., 168., 400.);
        assert_eq!(
            swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 400.),
            Step::Row
        );
        assert_eq!(swipes.0.borrow().settle.map(|s| s.to), Some(168.));
    }

    #[test]
    fn a_row_let_go_goes_the_way_the_finger_took_it() {
        // Opening: past a third opens, short of it shuts.
        assert_eq!(rest(70., 168., false), 168.);
        assert_eq!(rest(50., 168., false), 0.);
        // Closing: a third of the way shut shuts, less springs back open.
        assert_eq!(rest(100., 168., true), 0.);
        assert_eq!(rest(130., 168., true), 168.);
    }

    #[test]
    fn the_ease_starts_fast_and_lands_on_its_end() {
        assert_eq!(ease_out(0.), 0.);
        assert_eq!(ease_out(1.), 1.);
        assert!(ease_out(0.5) > 0.5);
    }

    #[test]
    fn a_sideways_pan_left_opens_the_row_and_takes_the_pan() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        assert_eq!(
            swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.),
            Step::List
        );
        assert_eq!(
            swipes.pan(&row, TouchPhase::Moved, true, -60., 168., 0.),
            Step::Row
        );
        assert_eq!(
            swipes.pan(&row, TouchPhase::Moved, true, -50., 168., 0.),
            Step::Row
        );
        assert_eq!(swipes.0.borrow().offset, 110. - super::SLOP);
        assert_eq!(
            swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 0.),
            Step::Row
        );
        let state = swipes.0.borrow();
        assert_eq!(state.settle.map(|s| s.to), Some(168.));
        assert_eq!(state.gesture, Gesture::Coasting);
    }

    #[test]
    fn a_small_wobble_or_a_pan_rightward_leaves_a_shut_row_shut() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.);
        assert_eq!(
            swipes.pan(&row, TouchPhase::Moved, true, -10., 168., 0.),
            Step::List
        );
        assert_eq!(swipes.0.borrow().offset, 0.);
        swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 0.);
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.);
        assert_eq!(
            swipes.pan(&row, TouchPhase::Moved, true, 60., 168., 0.),
            Step::List
        );
        assert_eq!(
            swipes.pan(&row, TouchPhase::Moved, true, 60., 168., 0.),
            Step::List
        );
        assert_eq!(swipes.0.borrow().offset, 0.);
    }

    #[test]
    fn a_pan_up_or_down_stays_the_lists() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.);
        assert_eq!(
            swipes.pan(&row, TouchPhase::Moved, true, 0., 168., 0.),
            Step::List
        );
        assert_eq!(
            swipes.pan(&row, TouchPhase::Moved, true, -50., 168., 0.),
            Step::List
        );
        assert_eq!(swipes.0.borrow().offset, 0.);
    }

    #[test]
    fn a_touch_elsewhere_shuts_the_open_row() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.);
        swipes.pan(&row, TouchPhase::Moved, true, -168., 168., 0.);
        swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 0.);
        swipes.pan(&row, TouchPhase::Started, false, 0., 168., 0.);
        assert_eq!(swipes.0.borrow().settle.map(|s| s.to), Some(0.));
    }

    #[test]
    fn a_touch_that_catches_the_rows_fling_and_lifts_is_a_tap() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.);
        swipes.pan(&row, TouchPhase::Moved, true, -168., 168., 0.);
        swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 0.);
        // gpui ends the fling, then starts a pan for the finger that caught it.
        assert_eq!(
            swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 0.),
            Step::Row
        );
        assert_eq!(
            swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.),
            Step::List
        );
        assert_eq!(
            swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 0.),
            Step::Tap
        );
    }

    #[test]
    fn a_pan_that_ends_without_catching_a_fling_is_no_tap() {
        let swipes = Swipes::default();
        let row = SharedString::from("a");
        swipes.pan(&row, TouchPhase::Started, true, 0., 168., 0.);
        assert_eq!(
            swipes.pan(&row, TouchPhase::Ended, true, 0., 168., 0.),
            Step::List
        );
    }
}
