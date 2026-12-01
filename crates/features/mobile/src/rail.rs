//! The turn rail of a chat on the phone: a pill of short strips, one for each message sent, on
//! gpui-kit's slider, so a thumb drawn up or down it scrubs through the chat a turn at a time.
//!
//! The pill stays out of the way until a finger swipes leftward from the transcript's right edge, and
//! the same finger, still down, then scrubs it as it moves up or down. It slides back out a moment
//! after the finger lets go (the chat screen times that), or at a tap anywhere else. It is drawn as glass, so the transcript shows
//! through it. The strips of the turns on screen are lit, and the turn being read has the longest. A finger on the pill covers the strips
//! under it, so while it is held a card at the transcript's top shows the turn the finger is on,
//! and the strips near it reach out from under the finger.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::rc::Rc;

use gpui::base::slider::{Slider, SliderEvent, SliderIndicator, SliderState, SliderThumb, SliderTrack};
use gpui::{
    AnimationExt as _, AnyElement, App, AppContext as _, Axis, DispatchPhase, Div, ElementId,
    Entity, FontWeight, Global, Hsla, InteractiveElement as _, IntoElement, MouseDownEvent,
    ParentElement as _, Pixels, Point, ScrollEvent, ScrollSource, SpringAnimation, SpringConfig,
    BoxShadow, Styled, TouchPhase, Window, black, canvas, div, point, prelude::FluentBuilder as _,
    px,
};
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xs};
use patchwork_protocol::messages::{Message, Part, Role};
use patchwork_views_chat::turns::{is_goal_upkeep, preview_text, strip_positions};

use crate::TOUCH;

/// Pixels between two strips, until the pill would pass the room it has.
const SPACING: f32 = 24.;
/// The least room the strips run down, so a short chat still makes a pill a thumb can drag.
const MIN_RUN: f32 = 96.;
/// Fewer turns than this need no rail.
const MIN_TURNS: usize = 2;
/// Room the pill leaves above and below it.
const ROOM: f32 = 64.;
/// How wide the pill is: a touch target's width.
const PILL: f32 = TOUCH;
/// The space between the pill's rounded ends and its first and last strip.
const PAD: f32 = 16.;
/// How far the pill stands from the screen's edge.
const MARGIN: f32 = 8.;
/// How far past the pill's sides a touch still takes it, so a thumb needs no aim.
const SLACK: f32 = 16.;
/// How far leftward a finger travels before the pill comes out.
const SWIPE: f32 = 40.;
/// How far in from the transcript's right edge a swipe has to start to bring the pill out: the
/// strip the pill stands in.
const EDGE: f32 = MARGIN + PILL + SLACK;
/// A strip's length: a turn off screen, the turn being read, and the one under a holding finger.
const SHORT: f32 = 10.;
const LONG: f32 = 16.;
const HELD: f32 = 26.;
/// How thick a strip is, at most.
const THICK: f32 = 3.;
/// The spring the pill slides in and out on: critically damped, settling in about a third of a
/// second.
const SPRING: SpringConfig = SpringConfig::new(300., 34.6, 1.);
/// How close to its end the spring has to come to rest.
const REST: f32 = 0.002;
/// How opaque the pill's glass is: enough that its strips read over the transcript's text.
const PILL_FILL: f32 = 0.55;
/// How opaque the held turn's card is: its text sits over the transcript's, so more than the pill.
const CARD_FILL: f32 = 0.85;

/// A message the person sent, at its row in the chat, and the last reply text after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Turn<'a> {
    pub row: usize,
    pub ask: &'a str,
    pub answer: Option<&'a str>,
}

/// The first text in message `m` with something in it, or its last when `last`.
fn text_of(m: &Message, last: bool) -> Option<&str> {
    fn text(part: &Part) -> Option<&str> {
        match part {
            Part::Text { text } if !text.trim().is_empty() => Some(text.as_str()),
            _ => None,
        }
    }
    if last {
        m.parts.iter().rev().find_map(text)
    } else {
        m.parts.iter().find_map(text)
    }
}

/// The turns among `messages`, in order. A `/compact` or a goal's upkeep is no turn, and the reply
/// to it answers no turn.
pub(crate) fn turns_of(messages: &[Message]) -> Vec<Turn<'_>> {
    let mut turns: Vec<Turn<'_>> = Vec::new();
    let mut answering = false;
    for (row, m) in messages.iter().enumerate() {
        match m.role {
            Role::User => {
                let ask = text_of(m, false).unwrap_or_default();
                answering = !is_goal_upkeep(ask) && ask.trim() != "/compact";
                if answering {
                    turns.push(Turn {
                        row,
                        ask,
                        answer: None,
                    });
                }
            }
            Role::Assistant => {
                if answering
                    && let Some(text) = text_of(m, true)
                    && let Some(turn) = turns.last_mut()
                {
                    turn.answer = Some(text);
                }
            }
        }
    }
    turns
}

/// The slider value of turn `at` of `count`, and the turn of a value: a vertical slider has its
/// lowest value at the bottom, where the newest turn is.
fn flipped(at: usize, count: usize) -> usize {
    count.saturating_sub(1).saturating_sub(at)
}

/// The first turn that starts among rows `seen`, first and last, or else the one being read above
/// them. `starts` holds the row each turn starts at.
fn current_turn(starts: &[usize], seen: Option<(usize, usize)>) -> Option<usize> {
    let (first, last) = seen?;
    let mut current = None;
    for (n, &row) in starts.iter().enumerate() {
        if row >= first {
            if row <= last {
                current = Some(n);
            }
            break;
        }
        current = Some(n);
    }
    current
}

/// Turns that land on the same pixel share a strip: first turn, last turn, and where it sits.
fn strip_groups(tops: &[f32]) -> Vec<(usize, usize, f32)> {
    let mut groups: Vec<(usize, usize, f32)> = Vec::new();
    for (index, &y) in tops.iter().enumerate() {
        match groups.last_mut() {
            Some(group) if (group.2 - y).abs() < 0.5 => group.1 = index,
            _ => groups.push((index, index, y)),
        }
    }
    groups
}

/// Where a pan over the transcript stands with the rail.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Sweep {
    /// No pan, or one the rail leaves alone.
    #[default]
    Idle,
    /// A pan that has gone this far sideways, and may yet be a swipe.
    Watching(f32),
    /// A pan that scrubs the rail, after a swipe brought it out or while it was out: the finger's
    /// height when it took the thumb, and the thumb's, and whether the finger has moved the thumb.
    Scrubbing { from: f32, thumb: f32, moved: bool },
    /// A swipe whose finger has let go, while the pan's fling runs out.
    Coasting,
}

/// The state of the pan over the transcript, kept from one frame to the next.
#[derive(Debug, Default)]
struct Swipe(Rc<Cell<Sweep>>);

/// Where a strip sits in the track, and how it looks.
struct Strip {
    left: f32,
    top: f32,
    length: f32,
    thick: f32,
    color: Hsla,
}

impl Strip {
    /// `el` drawn as this strip.
    fn on<E: Styled>(&self, el: E) -> E {
        el.absolute()
            .left(px(self.left))
            .top(px(self.top))
            .w(px(self.length))
            .h(px(self.thick))
            .rounded_full()
            .bg(self.color)
    }
}

/// The rail's slider, the rows its turns start at, the turn a finger holds, and whether it is out.
#[derive(Debug)]
pub(crate) struct Rail {
    /// Counts turns from the newest, as a vertical slider has its lowest value at the bottom.
    slider: Entity<SliderState>,
    /// The row each turn starts at, as last drawn, for the slider's value to scroll to.
    starts: Vec<usize>,
    /// The turn under the finger while the rail is held.
    held: Option<usize>,
    /// The turn last scrolled to, so a finger resting on one turn scrolls once.
    sent: Option<usize>,
    /// The slider's last turn and the turn it stands at, as last drawn, for [`Rail::sync`].
    stands: Option<(f32, f32)>,
    /// Whether the pill is out, or sliding out. The layer over the transcript reads it too, as a
    /// pan that starts while the pill is out scrubs it.
    shown: Rc<Cell<bool>>,
    /// The pan over the transcript that may swipe it out.
    swipe: Swipe,
}

impl Rail {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            slider: cx.new(|_| SliderState::new().min(0.).max(1.).step(1.)),
            starts: Vec::new(),
            held: None,
            sent: None,
            stands: None,
            shown: Rc::default(),
            swipe: Swipe::default(),
        }
    }

    /// The slider, whose events go to [`Rail::moved`].
    pub(crate) fn slider(&self) -> &Entity<SliderState> {
        &self.slider
    }

    /// Forgets the turn held and the one scrolled to, which belong to the chat just left, and
    /// puts the pill away.
    pub(crate) fn clear(&mut self) {
        self.held = None;
        self.sent = None;
        self.shown.set(false);
    }

    /// Brings the pill out.
    pub(crate) fn show(&mut self) {
        self.shown.set(true);
    }

    /// Puts the pill away unless a finger holds it. Whether that changed anything.
    pub(crate) fn hide(&mut self) -> bool {
        let hides = self.shown.get() && self.held.is_none();
        if hides {
            self.shown.set(false);
        }
        hides
    }

    /// Takes in the slider's `event`: the row to scroll to, when the finger reached a new turn.
    pub(crate) fn moved(&mut self, event: &SliderEvent) -> Option<usize> {
        let (value, released) = match event {
            SliderEvent::Change(value) => (value.end(), false),
            SliderEvent::Release(value) => (value.end(), true),
        };
        // The slider steps in whole turns from 0, so its value is a whole, positive number.
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a whole turn count"
        )]
        let turn = flipped(value.round().max(0.) as usize, self.starts.len());
        let row = (self.sent != Some(turn))
            .then(|| self.starts.get(turn).copied())
            .flatten();
        if row.is_some() {
            self.sent = Some(turn);
        }
        self.held = (!released).then_some(turn);
        if released {
            self.sent = None;
        }
        row
    }

    /// The pill for `turns`, at the right of a transcript `view` tall with rows `seen` in it, and
    /// while it is held, the card that shows the turn under the finger. A tap outside the pill
    /// calls `dismiss`. `None` for a chat with too few turns or a transcript too short to hold
    /// the pill. Call [`Rail::sync`] after it.
    pub(crate) fn render(
        &mut self,
        turns: &[Turn<'_>],
        seen: Option<(usize, usize)>,
        view: f32,
        dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        t: &Theme,
    ) -> Option<(AnyElement, Option<AnyElement>)> {
        let count = turns.len();
        if count < MIN_TURNS || view - ROOM - 2. * PAD < MIN_RUN {
            self.starts.clear();
            self.stands = None;
            return None;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a chat has far fewer turns than 2^23"
        )]
        let run = ((count - 1) as f32 * SPACING)
            .clamp(MIN_RUN, view - ROOM - 2. * PAD)
            .floor();
        let tall = run + 2. * PAD;
        let top = ((view - tall) / 2.).round();
        self.starts = turns.iter().map(|turn| turn.row).collect();
        let current = current_turn(&self.starts, seen);

        // The slider stands at the turn being read, unless a finger holds it somewhere else.
        #[expect(
            clippy::cast_precision_loss,
            reason = "a chat has far fewer turns than 2^23"
        )]
        let (max, value) = (
            (count - 1) as f32,
            flipped(current.unwrap_or(count - 1), count) as f32,
        );
        self.stands = Some((max, value));

        let held = self.held.filter(|&turn| turn < count);
        let groups = strip_groups(&strip_positions(count, run));
        let group_of = |turn: usize| {
            groups
                .iter()
                .position(|&(from, to, _)| from <= turn && turn <= to)
        };
        let (held_group, current_group) = (held.and_then(group_of), current.and_then(group_of));
        let mut thumb = None;
        let mut strips: Vec<Div> = Vec::new();
        for (n, &(from, to, y)) in groups.iter().enumerate() {
            let is_current = current_group == Some(n);
            let length = match held_group.map(|h| h.abs_diff(n)) {
                Some(0) => HELD,
                Some(1) => f32::midpoint(HELD, LONG),
                Some(2) => LONG,
                _ if is_current => LONG,
                _ => SHORT,
            };
            let lit = seen.is_some_and(|(first, last)| {
                self.starts[from..=to]
                    .iter()
                    .any(|&row| row >= first && row <= last)
            });
            let color = if lit || held_group == Some(n) {
                t.text.opacity(0.9)
            } else {
                t.text_subtle
            };
            // A strip is no thicker than half the room it has, so packed strips stay apart.
            let room = [n.checked_sub(1), Some(n + 1)]
                .into_iter()
                .flatten()
                .filter_map(|other| groups.get(other))
                .map(|other| (other.2 - y).abs())
                .fold(SPACING, f32::min);
            let thick = (room / 2.).floor().clamp(1., THICK);
            // In the track, which reaches `SLACK` past the pill on every side.
            let place = Strip {
                left: SLACK + ((PILL - length) / 2.).round(),
                top: SLACK + PAD + y - (thick / 2.).floor(),
                length,
                thick,
                color,
            };
            if is_current {
                // The slider's thumb is the strip of the turn being read.
                thumb = Some(place.on(SliderThumb::new(&self.slider).axis(Axis::Vertical)));
            } else {
                strips.push(place.on(div()));
            }
        }

        let named = held.or(current).unwrap_or(count - 1);
        let label = format!(
            "Turn {} of {count}: {}",
            named + 1,
            preview_text(turns[named].ask).unwrap_or_else(|| "message".into())
        );
        let shown = self.shown.get();
        let slider = Slider::new(&self.slider)
            .vertical()
            .accessibility_label(label)
            .absolute()
            .inset_0()
            .child(
                // The track takes touches a little past the pill, and the indicator marks where the
                // strips run, which the slider maps the finger's height onto.
                SliderTrack::new(&self.slider)
                    .axis(Axis::Vertical)
                    .absolute()
                    .top(px(-SLACK))
                    .bottom(px(-SLACK))
                    .left(px(-SLACK))
                    .right(px(-SLACK))
                    .child(
                        SliderIndicator::new(&self.slider)
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(SLACK + PAD))
                            .h(px(run)),
                    )
                    .children(strips)
                    .children(thumb),
            );
        let spring = SpringAnimation::new(SPRING)
            .to(if shown { 1. } else { 0. })
            .from(0.)
            .with_epsilon(REST);
        let rail = div()
            .id("chat.rail")
            .absolute()
            .top(px(top))
            .w(px(PILL))
            .h(px(tall))
            .map(|pill| glass(pill, PILL_FILL, t))
            .rounded_full()
            .on_mouse_down_out(dismiss)
            .child(slider)
            .with_spring(
                ElementId::from("chat.rail.spring"),
                spring,
                move |pill, amount: f32| {
                    // Out past the screen's edge when away, with the slack its touches take
                    // around it, so none of it lands on the screen.
                    let away = (1. - amount.clamp(0., 1.)) * (PILL + 2. * MARGIN + SLACK);
                    pill.right(px(MARGIN - away))
                },
            )
            .into_any_element();
        let card = held.map(|turn| card(&turns[turn], turn, count, t));
        Some((rail, card))
    }
}

impl Rail {
    /// Moves the slider to the turn being read, as the last [`Rail::render`] found it, unless a
    /// finger holds it somewhere else.
    pub(crate) fn sync(&self, cx: &mut App) {
        let Some((max, value)) = self.stands else {
            return;
        };
        let state = self.slider.read(cx);
        // Whole numbers both, so half a turn apart is a different turn.
        let differs = |a: f32, b: f32| (a - b).abs() > 0.5;
        if differs(state.max_value(), max)
            || (self.held.is_none() && differs(state.value().end(), value))
        {
            let held = self.held.is_some();
            self.slider.update(cx, |state, _| {
                let value = if held {
                    state.value().end().min(max)
                } else {
                    value
                };
                // The builders are the only way to a new range, so the state goes through them.
                *state = std::mem::replace(state, SliderState::new())
                    .max(max)
                    .default_value(value);
            });
        }
    }
}

/// The card at the transcript's top that shows turn `index` of `count` while a finger holds the
/// rail: what was asked, and the start of the reply.
fn card(turn: &Turn<'_>, index: usize, count: usize, t: &Theme) -> AnyElement {
    div()
        .absolute()
        .top_2()
        .left_4()
        .right(px(PILL + 2. * MARGIN))
        .map(|card| glass(card, CARD_FILL, t))
        .rounded(px(16.))
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .child(format!("Turn {} of {count}", index + 1)),
        )
        .child(
            div()
                .line_clamp(2)
                .text_size(px(fs_md()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text)
                .child(preview_text(turn.ask).unwrap_or_else(|| "Message".into())),
        )
        .children(turn.answer.and_then(preview_text).map(|answer| {
            div()
                .line_clamp(3)
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(answer)
        }))
        .into_any_element()
}

/// `el` drawn as glass: the raised surface at `fill` opacity over the transcript, a hairline edge,
/// a highlight along its top, and a soft shadow that lifts it off the page. gpui draws no blur
/// behind an element, so the fill stays high enough for the strips and text on it to read.
fn glass<E: Styled>(el: E, fill: f32, t: &Theme) -> E {
    el.bg(t.bg_elevated.opacity(fill))
        .border_1()
        .border_color(t.text.opacity(0.12))
        .shadow(vec![
            BoxShadow {
                color: t.text.opacity(0.10),
                offset: point(px(0.), px(1.)),
                blur_radius: px(0.),
                spread_radius: px(0.),
                inset: true,
            },
            BoxShadow {
                color: black().opacity(0.28),
                offset: point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            },
        ])
}

/// Where the finger on the screen is, as the platform last saw it: `None` with no finger down.
///
/// gpui locks a pan to the way it first moved, so a finger that swipes sideways and then moves up
/// or down is told only its sideways movement; the rail asks the platform where it is instead.
struct Finger(Rc<dyn Fn() -> Option<Point<Pixels>>>);

impl Global for Finger {}

/// Tells the turn rail how to find the finger on the screen, so a finger that swipes the rail out
/// can go on to scrub it. Without it a swipe still brings the rail out.
pub fn set_finger(finger: impl Fn() -> Option<Point<Pixels>> + 'static, cx: &mut App) {
    cx.set_global(Finger(Rc::new(finger)));
}

impl Rail {
    /// The layer over a transcript that watches its pans: one that starts at its right edge and
    /// goes leftward calls `on_swipe` and takes the rest of the pan, so the finger then scrubs the
    /// rail as it moves up or down, and calls `on_lift` when that finger lets go. While the pill
    /// is out, any pan on it scrubs the rail from the start. Other pans up and down pass on to the
    /// transcript. It draws nothing and takes no taps.
    pub(crate) fn sweep(
        &self,
        on_swipe: impl Fn(&mut Window, &mut App) + 'static,
        on_lift: impl Fn(&mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let (on_swipe, on_lift) = (Rc::new(on_swipe), Rc::new(on_lift));
        let (state, slider, shown) = (
            Rc::clone(&self.swipe.0),
            self.slider.clone(),
            Rc::clone(&self.shown),
        );
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let (on_swipe, on_lift, state, slider, shown) = (
                    Rc::clone(&on_swipe),
                    Rc::clone(&on_lift),
                    Rc::clone(&state),
                    slider.clone(),
                    Rc::clone(&shown),
                );
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    let now = match event.touch_phase {
                        TouchPhase::Started if bounds.contains(&event.position) => {
                            let at_edge = f32::from(bounds.right() - event.position.x) <= EDGE;
                            match finger(cx).filter(|_| shown.get()) {
                                // The pill is out: the finger takes the thumb where it stands,
                                // which holds the pill out until the finger lets go.
                                Some(at) => {
                                    cx.stop_propagation();
                                    let (from, thumb) = (f32::from(at.y), thumb_y(slider.read(cx)));
                                    let moved = scrub(&slider, thumb, from, window, cx);
                                    state.set(Sweep::Scrubbing { from, thumb, moved });
                                    return;
                                }
                                None if at_edge => Sweep::Watching(0.),
                                None => Sweep::Idle,
                            }
                        }
                        TouchPhase::Started => Sweep::Idle,
                        _ => state.get(),
                    };
                    let next = match now {
                        Sweep::Idle => Sweep::Idle,
                        Sweep::Watching(sideways) => {
                            let sideways = sideways + f32::from(event.delta.pixel_delta(px(1.)).x);
                            if sideways > 0. {
                                // Rightward is back, not the rail's.
                                Sweep::Idle
                            } else if -sideways >= SWIPE {
                                cx.stop_propagation();
                                on_swipe(window, cx);
                                finger(cx).map_or(Sweep::Coasting, |at| Sweep::Scrubbing {
                                    from: f32::from(at.y),
                                    thumb: thumb_y(slider.read(cx)),
                                    moved: false,
                                })
                            } else if matches!(
                                event.touch_phase,
                                TouchPhase::Ended | TouchPhase::Cancelled
                            ) {
                                Sweep::Idle
                            } else {
                                Sweep::Watching(sideways)
                            }
                        }
                        Sweep::Scrubbing { from, thumb, moved } => {
                            cx.stop_propagation();
                            match event.touch_phase {
                                TouchPhase::Ended | TouchPhase::Cancelled => {
                                    if moved {
                                        slider.update(cx, SliderState::handle_release);
                                    }
                                    on_lift(window, cx);
                                    Sweep::Coasting
                                }
                                TouchPhase::Started | TouchPhase::Moved => {
                                    let moved = scrub(&slider, thumb, from, window, cx) || moved;
                                    Sweep::Scrubbing { from, thumb, moved }
                                }
                            }
                        }
                        // The fling after the finger lets go is the swipe's too. A swipe with no
                        // finger to scrub with lets go here.
                        Sweep::Coasting => {
                            cx.stop_propagation();
                            if matches!(
                                event.touch_phase,
                                TouchPhase::Ended | TouchPhase::Cancelled
                            ) {
                                on_lift(window, cx);
                            }
                            Sweep::Coasting
                        }
                    };
                    state.set(next);
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

/// Moves the slider's thumb with the finger, from `thumb` where it stood when the finger was at
/// height `from`, wherever on the screen the finger is now. Whether the finger was found.
fn scrub(
    slider: &Entity<SliderState>,
    thumb: f32,
    from: f32,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let Some(at) = finger(cx) else {
        return false;
    };
    let y = thumb + f32::from(at.y) - from;
    let x = slider.read(cx).bounds().center().x;
    slider.update(cx, |slider, cx| {
        slider.update_value_by_position(Axis::Vertical, point(x, px(y)), false, window, cx);
    });
    true
}

/// Where the finger is, when the app said how to find it.
fn finger(cx: &App) -> Option<Point<Pixels>> {
    cx.try_global::<Finger>().and_then(|finger| (finger.0)())
}

/// How far down the window the slider's thumb stands: its lowest value is at the bottom.
fn thumb_y(slider: &SliderState) -> f32 {
    let bounds = slider.bounds();
    let span = slider.max_value() - slider.min_value();
    let share = if span > 0. {
        ((slider.value().end() - slider.min_value()) / span).clamp(0., 1.)
    } else {
        0.
    };
    f32::from(bounds.bottom()) - share * f32::from(bounds.size.height)
}

#[cfg(test)]
mod tests {
    use patchwork_protocol::messages::{Message, MessageStatus, Part, Role};

    use std::cell::Cell;
    use std::rc::Rc;

    use gpui::{
        Context, Entity, InputEvent as _, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, Styled as _, TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext,
        Window, div, point, px,
    };
    use gpui::base::slider::SliderEvent;
    use patchwork_design_theme::Theme;

    use super::{Rail, current_turn, flipped, set_finger, strip_groups, turns_of};

    fn sent(role: Role, parts: Vec<Part>) -> Message {
        Message {
            id: "m".into(),
            chat_id: "c".into(),
            role,
            parts,
            status: MessageStatus::Complete,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
        }
    }

    fn text(text: &str) -> Part {
        Part::Text { text: text.into() }
    }

    #[test]
    fn each_message_sent_starts_a_turn_answered_by_the_last_reply_text() {
        let messages = [
            sent(Role::User, vec![text("first")]),
            sent(Role::Assistant, vec![text("thinking"), text("done")]),
            sent(Role::Assistant, vec![]),
            sent(Role::User, vec![text("second")]),
        ];
        let turns = turns_of(&messages);
        assert_eq!(turns.len(), 2);
        assert_eq!(
            (turns[0].row, turns[0].ask, turns[0].answer),
            (0, "first", Some("done"))
        );
        assert_eq!(
            (turns[1].row, turns[1].ask, turns[1].answer),
            (3, "second", None)
        );
    }

    #[test]
    fn a_compact_is_no_turn_and_its_reply_answers_none() {
        let messages = [
            sent(Role::User, vec![text("ask")]),
            sent(Role::Assistant, vec![text("answer")]),
            sent(Role::User, vec![text("/compact")]),
            sent(Role::Assistant, vec![text("compacted")]),
        ];
        let turns = turns_of(&messages);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].answer, Some("answer"));
    }

    #[test]
    fn the_newest_turn_is_the_sliders_lowest_value() {
        assert_eq!(flipped(0, 5), 4);
        assert_eq!(flipped(4, 5), 0);
        assert_eq!(flipped(flipped(3, 5), 5), 3);
    }

    #[test]
    fn the_turn_read_is_the_first_that_starts_in_view() {
        let starts = [0, 4, 9, 15];
        assert_eq!(current_turn(&starts, Some((3, 10))), Some(1));
        assert_eq!(current_turn(&starts, Some((10, 13))), Some(2));
        assert_eq!(current_turn(&starts, None), None);
    }

    #[test]
    fn turns_on_one_pixel_share_a_strip() {
        let groups = strip_groups(&[0., 0., 4., 8., 8., 8.]);
        assert_eq!(groups, vec![(0, 1, 0.), (2, 2, 4.), (3, 5, 8.)]);
    }

    /// A view holding a rail over a chat of `turns` turns, as the chat screen does.
    struct Host {
        rail: Rail,
        messages: Vec<Message>,
        swiped: Rc<Cell<usize>>,
        /// How many times a finger that swiped or scrubbed the rail let go.
        lifted: Rc<Cell<usize>>,
        /// The pans the transcript under the rail was told of.
        scrolled: Rc<Cell<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
            let view = f32::from(window.viewport_size().height);
            let turns = turns_of(&self.messages);
            let rail = self
                .rail
                .render(&turns, None, view, |_, _, _| {}, &Theme::dark())
                .map(|(rail, _)| rail);
            self.rail.sync(cx);
            let (swiped, lifted, scrolled) = (
                Rc::clone(&self.swiped),
                Rc::clone(&self.lifted),
                Rc::clone(&self.scrolled),
            );
            div()
                .id("transcript")
                .size_full()
                .relative()
                .on_scroll(move |_, _, _| scrolled.set(scrolled.get() + 1))
                .child(self.rail.sweep(
                    move |_, _| swiped.set(swiped.get() + 1),
                    move |_, _| lifted.set(lifted.get() + 1),
                ))
                .children(rail)
        }
    }

    fn host(turns: usize, cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(Theme::dark());
        });
        let messages = (0..turns)
            .flat_map(|_| {
                [
                    sent(Role::User, vec![text("ask")]),
                    sent(Role::Assistant, vec![text("answer")]),
                ]
            })
            .collect();
        cx.add_window_view(|_, cx| Host {
            rail: Rail::new(cx),
            messages,
            swiped: Rc::default(),
            lifted: Rc::default(),
            scrolled: Rc::default(),
        })
    }

    fn touch(cx: &mut VisualTestContext, phase: TouchPhase, x: f32, y: f32) {
        cx.update(|window, cx| {
            window.dispatch_event(
                TouchEvent {
                    id: TouchId(1),
                    phase,
                    position: point(px(x), px(y)),
                    predicted_position: None,
                    force: None,
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
    }

    /// Where the finger is in the tests, which have no platform to ask.
    fn fake_finger(cx: &mut VisualTestContext) -> Rc<Cell<Option<gpui::Point<gpui::Pixels>>>> {
        let at = Rc::new(Cell::new(None));
        let finger = Rc::clone(&at);
        cx.update(|_, cx| set_finger(move || finger.get(), cx));
        at
    }

    /// Moves the fake finger to `x`, `y` and tells the window, as the platform does.
    fn finger_at(
        cx: &mut VisualTestContext,
        finger: &Cell<Option<gpui::Point<gpui::Pixels>>>,
        phase: TouchPhase,
        x: f32,
        y: f32,
    ) {
        finger.set(
            matches!(phase, TouchPhase::Started | TouchPhase::Moved).then(|| point(px(x), px(y))),
        );
        touch(cx, phase, x, y);
    }

    #[gpui::test]
    fn a_leftward_swipe_from_the_right_edge_brings_the_pill_out_and_the_same_finger_scrubs_it(
        cx: &mut TestAppContext,
    ) {
        let (host, cx) = host(5, cx);
        let finger = fake_finger(cx);
        let rows = Rc::new(std::cell::RefCell::new(Vec::new()));
        let slider = host.read_with(cx, |host, _| host.rail.slider().clone());
        let _seen = cx.update(|_, cx| {
            let (host, rows) = (host.clone(), Rc::clone(&rows));
            cx.subscribe(&slider, move |_, event: &SliderEvent, cx| {
                host.update(cx, |host, _| {
                    if let Some(row) = host.rail.moved(event) {
                        rows.borrow_mut().push(row);
                    }
                });
            })
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let (x, y) = (f32::from(size.width) - 24., f32::from(size.height) / 2.);
        // Leftward from the edge: the pill comes out and takes the pan.
        finger_at(cx, &finger, TouchPhase::Started, x, y);
        finger_at(cx, &finger, TouchPhase::Moved, x - 48., y);
        assert_eq!(host.read_with(cx, |host, _| host.swiped.get()), 1);
        // Then up, still down: the thumb leaves the newest turn at the bottom for the ones above,
        // and stops at the first.
        finger_at(cx, &finger, TouchPhase::Moved, x - 48., y - 40.);
        finger_at(cx, &finger, TouchPhase::Moved, x - 48., y - 400.);
        finger_at(cx, &finger, TouchPhase::Ended, x - 48., y - 400.);
        assert_eq!(rows.borrow().as_slice(), [4, 0]);
        assert_eq!(host.read_with(cx, |host, _| host.scrolled.get()), 0);
    }

    #[gpui::test]
    fn after_a_swipe_lets_go_a_new_pan_scrubs_the_pill_until_it_goes(cx: &mut TestAppContext) {
        let (host, cx) = host(5, cx);
        let finger = fake_finger(cx);
        let rows = Rc::new(std::cell::RefCell::new(Vec::new()));
        let slider = host.read_with(cx, |host, _| host.rail.slider().clone());
        let _seen = cx.update(|_, cx| {
            let (host, rows) = (host.clone(), Rc::clone(&rows));
            cx.subscribe(&slider, move |_, event: &SliderEvent, cx| {
                host.update(cx, |host, _| {
                    if let Some(row) = host.rail.moved(event) {
                        rows.borrow_mut().push(row);
                    }
                });
            })
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let (x, y) = (f32::from(size.width) / 3., f32::from(size.height) / 2.);
        // A swipe from the edge brings the pill out, and the finger lets go without scrubbing.
        let edge = f32::from(size.width) - 24.;
        finger_at(cx, &finger, TouchPhase::Started, edge, y);
        finger_at(cx, &finger, TouchPhase::Moved, edge - 48., y);
        finger_at(cx, &finger, TouchPhase::Ended, edge - 48., y);
        // Letting go is the cue to put the pill away; here it is brought out again by hand.
        assert_eq!(host.read_with(cx, |host, _| host.lifted.get()), 1);
        host.update(cx, |host, cx| {
            host.rail.show();
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // A new pan straight up, while the pill is out, scrubs it and leaves the transcript be.
        finger_at(cx, &finger, TouchPhase::Started, x, y);
        finger_at(cx, &finger, TouchPhase::Moved, x, y - 60.);
        finger_at(cx, &finger, TouchPhase::Moved, x, y - 400.);
        finger_at(cx, &finger, TouchPhase::Ended, x, y - 400.);
        assert_eq!(rows.borrow().last(), Some(&0));
        assert_eq!(host.read_with(cx, |host, _| host.scrolled.get()), 0);
        // Once the pill has gone, a pan up scrolls the transcript again.
        host.update(cx, |host, cx| {
            assert!(host.rail.hide());
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        finger_at(cx, &finger, TouchPhase::Started, x, y);
        finger_at(cx, &finger, TouchPhase::Moved, x, y - 60.);
        finger_at(cx, &finger, TouchPhase::Moved, x, y - 120.);
        finger_at(cx, &finger, TouchPhase::Ended, x, y - 120.);
        assert!(host.read_with(cx, |host, _| host.scrolled.get()) > 0);
    }

    #[gpui::test]
    fn a_swipe_rightward_or_away_from_the_edge_leaves_the_pill_away(cx: &mut TestAppContext) {
        let (host, cx) = host(5, cx);
        let finger = fake_finger(cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let (width, y) = (f32::from(size.width), f32::from(size.height) / 2.);
        let swipes = [
            (width / 3., width / 3. - 120.),
            (width / 3., width / 3. + 120.),
            (width - 24., width - 24. + 20.),
            (8., 200.),
        ];
        for (from, to) in swipes {
            finger_at(cx, &finger, TouchPhase::Started, from, y);
            finger_at(cx, &finger, TouchPhase::Moved, to, y);
            finger_at(cx, &finger, TouchPhase::Ended, to, y);
        }
        assert_eq!(host.read_with(cx, |host, _| host.swiped.get()), 0);
    }

    #[gpui::test]
    fn a_pan_up_or_down_scrolls_the_transcript_and_leaves_the_pill_away(cx: &mut TestAppContext) {
        let (host, cx) = host(5, cx);
        let finger = fake_finger(cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let (x, y) = (f32::from(size.width) / 3., f32::from(size.height) / 2.);
        finger_at(cx, &finger, TouchPhase::Started, x, y);
        finger_at(cx, &finger, TouchPhase::Moved, x + 4., y - 60.);
        finger_at(cx, &finger, TouchPhase::Moved, x + 30., y - 120.);
        finger_at(cx, &finger, TouchPhase::Ended, x + 30., y - 120.);
        host.read_with(cx, |host, _| {
            assert_eq!(host.swiped.get(), 0);
            assert!(host.scrolled.get() > 0);
        });
    }

    #[gpui::test]
    fn a_finger_on_the_pill_scrubs_to_the_turn_at_its_height(cx: &mut TestAppContext) {
        let (host, cx) = host(5, cx);
        let rows = Rc::new(std::cell::RefCell::new(Vec::new()));
        let slider = host.update(cx, |host, cx| {
            host.rail.show();
            cx.notify();
            host.rail.slider().clone()
        });
        let _seen = cx.update(|_, cx| {
            let (host, rows) = (host.clone(), Rc::clone(&rows));
            cx.subscribe(&slider, move |_, event: &SliderEvent, cx| {
                host.update(cx, |host, _| {
                    if let Some(row) = host.rail.moved(event) {
                        rows.borrow_mut().push(row);
                    }
                });
            })
        });
        // Frames until the pill has slid out and the slider has its bounds.
        for _ in 0..3 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(300));
        }
        let bounds = slider.read_with(cx, |slider, _| slider.bounds());
        let x = f32::from(bounds.center().x);
        let middle = f32::from(bounds.center().y);
        // The strips run 96 tall around the middle: the first turn at the top, the last at the
        // bottom, each at row 2 × its turn.
        touch(cx, TouchPhase::Started, x, middle - 48.);
        touch(cx, TouchPhase::Moved, x, middle);
        touch(cx, TouchPhase::Moved, x, middle + 200.);
        touch(cx, TouchPhase::Ended, x, middle + 200.);
        assert_eq!(rows.borrow().as_slice(), [0, 4, 8]);
    }

    #[gpui::test]
    fn the_pill_stays_out_while_a_finger_holds_it(cx: &mut TestAppContext) {
        let mut rail = cx.update(Rail::new);
        rail.show();
        let _ = rail.moved(&SliderEvent::Change(0f32.into()));
        assert!(!rail.hide());
        assert!(rail.shown.get());
        let _ = rail.moved(&SliderEvent::Release(0f32.into()));
        assert!(rail.hide());
        assert!(!rail.shown.get());
    }
}
