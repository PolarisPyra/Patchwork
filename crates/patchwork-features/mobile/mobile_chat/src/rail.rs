//! The turn rail of a chat on the phone: a pill of short strips, one for each message sent, on
//! gpui-kit's slider, so a thumb drawn up or down it scrubs through the chat a turn at a time.
//!
//! The pill stays out of the way until the turns button in the chat's top bar brings it out, and
//! stays out until that button puts it away. A finger on it scrubs it as it moves up or down. It
//! is drawn as glass, so the transcript shows through it. The strips of the turns on screen are
//! lit, and the turn being read has the longest. A finger on the pill covers the strips under it,
//! so while it is held a card at the transcript's top shows the turn the finger is on, and the
//! strips near it reach out from under the finger.

// Rust guideline compliant 2026-10-09

use std::cell::Cell;
use std::rc::Rc;

use gpui::base::slider::{Slider, SliderEvent, SliderIndicator, SliderState, SliderThumb, SliderTrack};
use gpui::{
    AnimationExt as _, AnyElement, App, AppContext as _, Axis, Bounds, BoxShadow, DispatchPhase,
    Div, ElementId, Entity, FontWeight, HitboxBehavior, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, PathBuilder, ScrollEvent, ScrollSource, SpringAnimation, SpringConfig,
    Styled, TouchPhase, Window, canvas, div, point, prelude::FluentBuilder as _, px, size,
};
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xs};
use patchwork_protocol::messages::{Message, Part, Role};
use patchwork_design_theme::chat::turns::{is_goal_upkeep, preview_text, strip_positions};

use patchwork_mobile_shared::{Haptic, TOUCH};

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
/// A strip's length: a turn off screen, the turn being read, and the one under a holding finger.
const SHORT: f32 = 10.;
const LONG: f32 = 16.;
const HELD: f32 = 26.;
/// How thick a strip is, at most.
const THICK: f32 = 3.;
/// The spring the pill slides in and out on: critically damped, settling in about a third of a
/// second.
const SPRING: SpringConfig = SpringConfig::new(110., 21., 1.);
const DRAG_SPRING: SpringConfig = SpringConfig::new(2200., 94., 1.);
/// How close to its end the spring has to come to rest.
const REST: f32 = 0.002;
const EDGE_OPEN: f32 = 80.;
const EDGE_CLOSE: f32 = PILL + MARGIN + SLACK + 24.;
const EXCLUSION_WIDTH: f32 = 36.;
const PULL_SPAN: f32 = 72.;
const COMMIT_PULL: f32 = 0.45;
const SETTLED: f32 = 0.995;
const DROP_MIN: f32 = 12.;
const DROP_HEAD: f32 = 64.;
const DROP_TAIL: f32 = 48.;
const STEM: f32 = 0.35;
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
    let index = starts.partition_point(|&row| row < first);
    if starts.get(index).is_some_and(|&row| row <= last) {
        Some(index)
    } else {
        index.checked_sub(1)
    }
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

fn strip_group_of(groups: &[(usize, usize, f32)], turn: usize) -> Option<usize> {
    let index = groups.partition_point(|&(_, to, _)| to < turn);
    groups
        .get(index)
        .filter(|&&(from, _, _)| from <= turn)
        .map(|_| index)
}

#[derive(Debug, Default)]
struct StripGeometry {
    key: Option<(usize, u32)>,
    groups: Vec<(usize, usize, f32)>,
}

#[derive(Debug, Default)]
struct RailLabel {
    source: Option<(usize, usize, String)>,
    label: String,
}

impl RailLabel {
    fn get(&mut self, turn: usize, count: usize, text: &str) -> &str {
        if !self
            .source
            .as_ref()
            .is_some_and(|(old_turn, old_count, old_text)| {
                *old_turn == turn && *old_count == count && old_text == text
            })
        {
            self.label = format!(
                "Turn {} of {count}: {}",
                turn + 1,
                preview_text(text).unwrap_or_else(|| "message".into())
            );
            self.source = Some((turn, count, text.to_owned()));
        }
        &self.label
    }
}

impl StripGeometry {
    fn groups(&mut self, count: usize, run: f32) -> &[(usize, usize, f32)] {
        let key = (count, run.to_bits());
        if self.key != Some(key) {
            self.groups = strip_groups(&strip_positions(count, run));
            self.key = Some(key);
        }
        &self.groups
    }
}

fn has_visible_turn(starts: &[usize], first: usize, last: usize) -> bool {
    let index = starts.partition_point(|&row| row < first);
    starts.get(index).is_some_and(|&row| row <= last)
}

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

/// Taps the motor as a pull crosses the point where letting go acts, `armed` past it, having
/// been past it when `ticked`: activate going over, deactivate coming back. Whether it is past.
fn threshold(ticked: bool, armed: bool, cx: &App) -> bool {
    if armed != ticked {
        patchwork_mobile_shared::haptic(
            if armed {
                Haptic::GestureThresholdActivate
            } else {
                Haptic::GestureThresholdDeactivate
            },
            cx,
        );
    }
    armed
}

#[derive(Debug, Clone, Copy, Default)]
enum SweepState {
    #[default]
    Idle,
    Watching {
        start: (f32, f32),
        trail: (f32, f32),
        closing: bool,
    },
    Opening {
        start_x: f32,
        trail: (f32, f32),
        pull: f32,
        ticked: bool,
    },
    Closing {
        start_x: f32,
        trail: (f32, f32),
        pull: f32,
        ticked: bool,
    },
    Coasting,
    Ignored,
}

/// The rail's slider, the rows its turns start at, the turn a finger holds, and whether it is out.
#[derive(Debug)]
pub(crate) struct Rail {
    /// Counts turns from the newest, as a vertical slider has its lowest value at the bottom.
    slider: Entity<SliderState>,
    /// The row each turn starts at, as last drawn, for the slider's value to scroll to.
    starts: Vec<usize>,
    geometry: StripGeometry,
    label: RailLabel,
    /// The turn under the finger while the rail is held.
    held: Option<usize>,
    /// The turn last scrolled to, so a finger resting on one turn scrolls once.
    sent: Option<usize>,
    /// The slider's last turn and the turn it stands at, as last drawn, for [`Rail::sync`].
    stands: Option<(f32, f32)>,
    /// Whether the pill is out, or sliding out. The layer over the transcript reads it too, as a
    /// pan that starts while the pill is out scrubs it.
    shown: Rc<Cell<bool>>,
    live_pull: Rc<Cell<Option<f32>>>,
    anchor_y: Rc<Cell<Option<f32>>>,
    sweep_state: Rc<Cell<SweepState>>,
}

impl Rail {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            slider: cx.new(|_| SliderState::new().min(0.).max(1.).step(1.)),
            starts: Vec::new(),
            geometry: StripGeometry::default(),
            label: RailLabel::default(),
            held: None,
            sent: None,
            stands: None,
            shown: Rc::default(),
            live_pull: Rc::default(),
            anchor_y: Rc::default(),
            sweep_state: Rc::default(),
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
        self.live_pull.set(None);
        self.anchor_y.set(None);
        self.sweep_state.set(SweepState::Idle);
    }

    /// Brings the pill out.
    pub(crate) fn show(&mut self) {
        self.shown.set(true);
        self.live_pull.set(None);
    }

    /// Whether the pill is out.
    pub(crate) fn is_out(&self) -> bool {
        self.shown.get()
    }

    /// Puts the pill away unless a finger holds it. Whether that changed anything.
    pub(crate) fn hide(&mut self) -> bool {
        let hides = self.shown.get() && self.held.is_none();
        if hides {
            self.shown.set(false);
            self.live_pull.set(None);
            self.anchor_y.set(None);
        }
        hides
    }

    pub(crate) fn busy(&self) -> bool {
        self.held.is_some() || self.live_pull.get().is_some()
    }

    pub(crate) fn dismiss(&mut self) {
        self.held = None;
        self.sent = None;
        self.shown.set(false);
        self.live_pull.set(None);
    }

    pub(crate) fn sweep(
        &self,
        on_update: impl Fn(&mut Window, &mut App) + 'static,
        on_open: impl Fn(&mut Window, &mut App) + 'static,
        on_close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let shown = Rc::clone(&self.shown);
        let live_pull = Rc::clone(&self.live_pull);
        let anchor_y = Rc::clone(&self.anchor_y);
        let sweep_state = Rc::clone(&self.sweep_state);
        let on_update = Rc::new(on_update);
        let on_open = Rc::new(on_open);
        let on_close = Rc::new(on_close);
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                if patchwork_mobile_shared::overlay::is_open(cx) {
                    patchwork_mobile_shared::exclude_system_gesture(None, cx);
                } else {
                    let width = f32::from(bounds.size.width).min(EXCLUSION_WIDTH);
                    let strip = Bounds::new(
                        point(bounds.right() - px(width), bounds.origin.y),
                        size(px(width), bounds.size.height),
                    );
                    patchwork_mobile_shared::exclude_system_gesture(Some(strip), cx);
                }
                let shown = Rc::clone(&shown);
                let live_pull = Rc::clone(&live_pull);
                let anchor_y = Rc::clone(&anchor_y);
                let sweep_state = Rc::clone(&sweep_state);
                let on_update = Rc::clone(&on_update);
                let on_open = Rc::clone(&on_open);
                let on_close = Rc::clone(&on_close);
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.source != ScrollSource::Touch {
                        return;
                    }
                    let delta = event.delta.pixel_delta(px(1.));
                    let step = (f32::from(delta.x), f32::from(delta.y));
                    if event.touch_phase == TouchPhase::Started {
                        live_pull.set(None);
                        if !bounds.contains(&event.position)
                            || !hitbox.is_hovered_at(event.position, window)
                        {
                            sweep_state.set(SweepState::Ignored);
                            return;
                        }
                        let from_right = f32::from(bounds.right() - event.position.x);
                        let closing = shown.get();
                        let edge = if closing { EDGE_CLOSE } else { EDGE_OPEN };
                        if from_right < 0. || from_right > edge {
                            sweep_state.set(SweepState::Ignored);
                            return;
                        }
                        let start = (f32::from(event.position.x), f32::from(event.position.y));
                        let trail = (start.0 + step.0, start.1 + step.1);
                        sweep_state.set(SweepState::Watching {
                            start,
                            trail,
                            closing,
                        });
                    }
                    let clamp_anchor = |y: f32| {
                        let height = f32::from(bounds.size.height);
                        let local = y - f32::from(bounds.origin.y);
                        let min_y = ROOM.min(height / 2.);
                        let max_y = (height - ROOM).max(min_y);
                        local.clamp(min_y, max_y)
                    };
                    match sweep_state.get() {
                        SweepState::Idle | SweepState::Ignored => {}
                        SweepState::Coasting => {
                            cx.stop_propagation();
                            if event.touch_phase == TouchPhase::Cancelled {
                                sweep_state.set(SweepState::Idle);
                            }
                        }
                        SweepState::Watching {
                            start,
                            mut trail,
                            closing,
                        } => {
                            if event.touch_phase == TouchPhase::Moved {
                                trail = (trail.0 + step.0, trail.1 + step.1);
                            } else if matches!(
                                event.touch_phase,
                                TouchPhase::Ended | TouchPhase::Cancelled
                            ) {
                                sweep_state.set(SweepState::Idle);
                                return;
                            }
                            let dx = trail.0 - start.0;
                            let dy = trail.1 - start.1;
                            let slop = patchwork_mobile_shared::touch_slop(cx);
                            if dy.abs() > slop && dy.abs() > dx.abs() {
                                sweep_state.set(SweepState::Ignored);
                                return;
                            }
                            if !closing && -dx > slop && -dx > dy.abs() {
                                let pull = ((-dx - slop) / PULL_SPAN).clamp(0., 1.);
                                let ticked = pull >= COMMIT_PULL;
                                if ticked {
                                    patchwork_mobile_shared::haptic(
                                        Haptic::GestureThresholdActivate,
                                        cx,
                                    );
                                }
                                anchor_y.set(Some(clamp_anchor(trail.1)));
                                live_pull.set(Some(pull));
                                sweep_state.set(SweepState::Opening {
                                    start_x: start.0 - slop,
                                    trail,
                                    pull,
                                    ticked,
                                });
                                cx.stop_propagation();
                                on_update(window, cx);
                                window.refresh();
                            } else if closing && dx > slop && dx > dy.abs() {
                                let pull = (1. - (dx - slop) / PULL_SPAN).clamp(0., 1.);
                                let ticked = pull <= 1. - COMMIT_PULL;
                                if ticked {
                                    patchwork_mobile_shared::haptic(
                                        Haptic::GestureThresholdActivate,
                                        cx,
                                    );
                                }
                                anchor_y.set(Some(clamp_anchor(trail.1)));
                                live_pull.set(Some(pull));
                                sweep_state.set(SweepState::Closing {
                                    start_x: start.0 + slop,
                                    trail,
                                    pull,
                                    ticked,
                                });
                                cx.stop_propagation();
                                on_update(window, cx);
                                window.refresh();
                            } else {
                                sweep_state.set(SweepState::Watching {
                                    start,
                                    trail,
                                    closing,
                                });
                            }
                        }
                        SweepState::Opening {
                            start_x,
                            mut trail,
                            mut pull,
                            mut ticked,
                        } => {
                            cx.stop_propagation();
                            match event.touch_phase {
                                TouchPhase::Started | TouchPhase::Moved => {
                                    trail = (trail.0 + step.0, trail.1 + step.1);
                                    pull = ((start_x - trail.0) / PULL_SPAN).clamp(0., 1.);
                                    ticked = threshold(ticked, pull >= COMMIT_PULL, cx);
                                    let anchor = clamp_anchor(trail.1);
                                    let changed = live_pull.get() != Some(pull)
                                        || anchor_y.get() != Some(anchor);
                                    anchor_y.set(Some(anchor));
                                    live_pull.set(Some(pull));
                                    sweep_state.set(SweepState::Opening {
                                        start_x,
                                        trail,
                                        pull,
                                        ticked,
                                    });
                                    if changed {
                                        on_update(window, cx);
                                        window.refresh();
                                    }
                                }
                                TouchPhase::Ended | TouchPhase::Cancelled => {
                                    let commit = event.touch_phase == TouchPhase::Ended
                                        && pull >= COMMIT_PULL;
                                    live_pull.set(None);
                                    sweep_state.set(if event.touch_phase == TouchPhase::Ended {
                                        SweepState::Coasting
                                    } else {
                                        SweepState::Idle
                                    });
                                    patchwork_mobile_shared::absorb_fling(cx);
                                    if commit {
                                        on_open(window, cx);
                                    } else {
                                        on_update(window, cx);
                                    }
                                    window.refresh();
                                }
                            }
                        }
                        SweepState::Closing {
                            start_x,
                            mut trail,
                            mut pull,
                            mut ticked,
                        } => {
                            cx.stop_propagation();
                            match event.touch_phase {
                                TouchPhase::Started | TouchPhase::Moved => {
                                    trail = (trail.0 + step.0, trail.1 + step.1);
                                    pull = (1. - ((trail.0 - start_x) / PULL_SPAN).max(0.))
                                        .clamp(0., 1.);
                                    ticked = threshold(ticked, pull <= 1. - COMMIT_PULL, cx);
                                    let anchor = clamp_anchor(trail.1);
                                    let changed = live_pull.get() != Some(pull)
                                        || anchor_y.get() != Some(anchor);
                                    anchor_y.set(Some(anchor));
                                    live_pull.set(Some(pull));
                                    sweep_state.set(SweepState::Closing {
                                        start_x,
                                        trail,
                                        pull,
                                        ticked,
                                    });
                                    if changed {
                                        on_update(window, cx);
                                        window.refresh();
                                    }
                                }
                                TouchPhase::Ended | TouchPhase::Cancelled => {
                                    let close = event.touch_phase == TouchPhase::Ended
                                        && pull <= 1. - COMMIT_PULL;
                                    live_pull.set(None);
                                    sweep_state.set(if event.touch_phase == TouchPhase::Ended {
                                        SweepState::Coasting
                                    } else {
                                        SweepState::Idle
                                    });
                                    patchwork_mobile_shared::absorb_fling(cx);
                                    if close {
                                        on_close(window, cx);
                                    } else {
                                        on_update(window, cx);
                                    }
                                    window.refresh();
                                }
                            }
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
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
    /// while it is held, the card that shows the turn under the finger. `None` for a chat with too few turns or a transcript too short to hold
    /// the pill. Call [`Rail::sync`] after it.
    pub(crate) fn render(
        &mut self,
        turns: &[Turn<'_>],
        seen: Option<(usize, usize)>,
        view: f32,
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
        self.starts.clear();
        self.starts.extend(turns.iter().map(|turn| turn.row));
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
        let groups = self.geometry.groups(count, run);
        let group_of = |turn: usize| strip_group_of(groups, turn);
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
                has_visible_turn(&self.starts[from..=to], first, last)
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
        let label = self.label.get(named, count, turns[named].ask).to_owned();
        let shown = self.shown.get();
        let live = self.live_pull.get();
        let pill_center_y = top + tall / 2.;
        let anchor = self.anchor_y.get().unwrap_or(pill_center_y);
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
        let target = live.unwrap_or(if shown { 1. } else { 0. });
        let config = if live.is_some() { DRAG_SPRING } else { SPRING };
        let spring = SpringAnimation::new(config)
            .to(target)
            .from(0.)
            .with_epsilon(REST);
        let theme = *t;
        let rail = div()
            .id("chat.rail.layer")
            .absolute()
            .inset_0()
            .with_spring(
                ElementId::from("chat.rail.spring"),
                spring,
                move |layer, amount: f32| {
                    let p = amount.clamp(0., 1.);
                    let shape = morph(p, anchor, pill_center_y, tall);
                    let settled = p >= SETTLED;
                    let blob = shape.is_some().then(|| {
                        canvas(
                            |_, _, _| {},
                            move |bounds, (), window, _| {
                                if let Some(shape) = shape {
                                    paint_blob(bounds, &shape, p, &theme, window);
                                }
                            },
                        )
                        .absolute()
                        .inset_0()
                    });
                    let content = div()
                        .absolute()
                        .inset_0()
                        .opacity(smoothstep(0.55, 0.95, p))
                        .child(slider);
                    let pill = div()
                        .id("chat.rail")
                        .absolute()
                        .rounded_full()
                        .when(!settled, Styled::overflow_hidden)
                        .child(content);
                    let pill = match shape {
                        Some(shape) => pill
                            .top(px(shape.top))
                            .h(px(shape.h))
                            .w(px(shape.w))
                            .right(px(shape.gap)),
                        None => pill
                            .top(px(top))
                            .h(px(tall))
                            .w(px(PILL))
                            .right(px(-(PILL + 2. * MARGIN + SLACK)))
                            .opacity(0.),
                    };
                    layer.children(blob).child(pill)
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
/// and a highlight along its top. gpui draws no blur
/// behind an element, so the fill stays high enough for the strips and text on it to read.
fn glass<E: Styled>(el: E, fill: f32, t: &Theme) -> E {
    el.bg(t.bg_elevated.opacity(fill))
        .border_1()
        .border_color(t.text.opacity(0.12))
        .shadow(vec![BoxShadow {
            color: t.text.opacity(0.10),
            offset: point(px(0.), px(1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        }])
}

fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Morph {
    gap: f32,
    w: f32,
    top: f32,
    h: f32,
    neck: f32,
}

fn morph(p: f32, anchor_y: f32, center_y: f32, tall: f32) -> Option<Morph> {
    if p <= 0.002 {
        return None;
    }
    let grow = smoothstep(0., 0.4, p);
    let narrow = smoothstep(0.3, 0.7, p);
    let stretch = smoothstep(0.35, 0.9, p);
    let head = lerp(DROP_MIN, DROP_HEAD, grow);
    let w = lerp(head, PILL, narrow);
    let h = lerp(head, tall, stretch).max(w);
    let gap = lerp(lerp(2., DROP_TAIL, grow), MARGIN, smoothstep(0.5, 0.95, p));
    let cy = lerp(anchor_y, center_y, smoothstep(0.2, 0.85, p));
    Some(Morph {
        gap,
        w,
        top: cy - h / 2.,
        h,
        neck: 1. - smoothstep(0.75, 0.98, p),
    })
}

fn arc(builder: &mut PathBuilder, center: (f32, f32), r: f32, from: f32, to: f32) {
    let turns = ((to - from).abs() / std::f32::consts::FRAC_PI_2)
        .ceil()
        .max(1.);
    let step = (to - from) / turns;
    let k = 4. / 3. * (step / 4.).tan() * r;
    let at = |angle: f32| (center.0 + r * angle.cos(), center.1 + r * angle.sin());
    let mut a = from;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a handful of quarter turns"
    )]
    for _ in 0..turns as usize {
        let b = a + step;
        let (p0, p3) = (at(a), at(b));
        let c1 = (p0.0 - k * a.sin(), p0.1 + k * a.cos());
        let c2 = (p3.0 + k * b.sin(), p3.1 - k * b.cos());
        builder.cubic_bezier_to(
            point(px(p3.0), px(p3.1)),
            point(px(c1.0), px(c1.1)),
            point(px(c2.0), px(c2.1)),
        );
        a = b;
    }
}

fn cubic(builder: &mut PathBuilder, c1: (f32, f32), c2: (f32, f32), to: (f32, f32)) {
    builder.cubic_bezier_to(
        point(px(to.0), px(to.1)),
        point(px(c1.0), px(c1.1)),
        point(px(c2.0), px(c2.1)),
    );
}

fn blob_outline(builder: &mut PathBuilder, edge_x: f32, origin_y: f32, shape: &Morph) {
    use std::f32::consts::PI;
    let r = shape.w / 2.;
    let xr = edge_x - shape.gap;
    let cx = xr - r;
    let yt = origin_y + shape.top;
    let yb = yt + shape.h;
    let cy = yt + shape.h / 2.;
    let (top_c, bottom_c) = ((cx, yt + r), (cx, yb - r));
    let tip_x = lerp(xr, edge_x, shape.neck);
    if tip_x - xr <= 0.5 {
        builder.move_to(point(px(xr), px(top_c.1)));
        arc(builder, top_c, r, 0., -PI);
        builder.line_to(point(px(cx - r), px(bottom_c.1)));
        arc(builder, bottom_c, r, PI, 0.);
        builder.close();
        return;
    }
    let stem = r * STEM * shape.neck * shape.neck;
    let alpha = (r / (tip_x - cx)).clamp(-1., 1.).acos();
    let wall = (bottom_c.1 - top_c.1) / 2.;
    let reach = (r * alpha.sin() + 0.8 * wall.min(r) * shape.neck).min(wall + r * 0.98);
    let u = {
        let (dx, dy) = (r.mul_add(alpha.cos(), cx) - tip_x, -r * alpha.sin());
        let len = dx.hypot(dy).max(1e-3);
        let (x, y) = (lerp(dx / len, -1., 0.5), lerp(dy / len, 0., 0.5));
        let len = x.hypot(y).max(1e-3);
        (x / len, y / len)
    };
    let (e, t, theta) = if reach <= wall {
        ((xr, cy - reach), (0., -1.), 0.)
    } else {
        let theta = -((reach - wall) / r).clamp(0., 1.).asin();
        (
            (r.mul_add(theta.cos(), cx), r.mul_add(theta.sin(), top_c.1)),
            (theta.sin(), -theta.cos()),
            theta,
        )
    };
    let (upper, lower) = ((tip_x, cy - stem), (tip_x, cy + stem));
    let span = (e.0 - upper.0).hypot(e.1 - upper.1) / 3.;
    builder.move_to(point(px(upper.0), px(upper.1)));
    cubic(
        builder,
        (u.0.mul_add(span, upper.0), u.1.mul_add(span, upper.1)),
        (t.0.mul_add(-span, e.0), t.1.mul_add(-span, e.1)),
        e,
    );
    if reach <= wall {
        builder.line_to(point(px(xr), px(top_c.1)));
    }
    arc(builder, top_c, r, theta, -PI);
    builder.line_to(point(px(cx - r), px(bottom_c.1)));
    arc(builder, bottom_c, r, PI, -theta);
    let e_low = (e.0, 2. * cy - e.1);
    if reach <= wall {
        builder.line_to(point(px(e_low.0), px(e_low.1)));
    }
    cubic(
        builder,
        ((-t.0).mul_add(span, e_low.0), t.1.mul_add(span, e_low.1)),
        (u.0.mul_add(span, lower.0), (-u.1).mul_add(span, lower.1)),
        lower,
    );
    if stem > 0.01 {
        let nose = (stem.mul_add(1.3, tip_x), cy);
        let toward = |from: (f32, f32)| {
            (
                (nose.0 - from.0).mul_add(2. / 3., from.0),
                (nose.1 - from.1).mul_add(2. / 3., from.1),
            )
        };
        cubic(builder, toward(lower), toward(upper), upper);
    }
    builder.close();
}

fn paint_blob(bounds: Bounds<gpui::Pixels>, shape: &Morph, p: f32, t: &Theme, window: &mut Window) {
    let alpha = smoothstep(0., 0.12, p);
    if alpha <= 0.005 {
        return;
    }
    let edge_x = f32::from(bounds.right());
    let origin_y = f32::from(bounds.origin.y);
    let mut body = PathBuilder::fill();
    blob_outline(&mut body, edge_x, origin_y, shape);
    if let Ok(path) = body.build() {
        window.paint_path(path, t.bg_elevated.opacity(PILL_FILL * alpha));
    }
    let mut rim = PathBuilder::stroke(px(1.));
    blob_outline(&mut rim, edge_x, origin_y, shape);
    if let Ok(path) = rim.build() {
        window.paint_path(path, t.text.opacity(0.12 * alpha));
    }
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

    use super::{Rail, current_turn, flipped, strip_groups, turns_of};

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
            background: Vec::new(),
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
        assert_eq!(current_turn(&[], Some((0, 10))), None);
        assert_eq!(current_turn(&[3, 7], Some((0, 2))), None);
        assert_eq!(current_turn(&[3, 7], Some((4, 6))), Some(0));
        assert_eq!(current_turn(&[3, 7], Some((8, 9))), Some(1));
    }

    #[test]
    fn turns_on_one_pixel_share_a_strip() {
        let groups = strip_groups(&[0., 0., 4., 8., 8., 8.]);
        assert_eq!(groups, vec![(0, 1, 0.), (2, 2, 4.), (3, 5, 8.)]);
        assert_eq!(super::strip_group_of(&groups, 0), Some(0));
        assert_eq!(super::strip_group_of(&groups, 1), Some(0));
        assert_eq!(super::strip_group_of(&groups, 2), Some(1));
        assert_eq!(super::strip_group_of(&groups, 5), Some(2));
        assert_eq!(super::strip_group_of(&groups, 6), None);
    }

    #[test]
    fn strip_geometry_updates_when_count_or_height_changes() {
        let mut geometry = super::StripGeometry::default();
        for (count, height) in [(5, 100.), (5, 100.), (6, 100.), (6, 150.)] {
            assert_eq!(
                geometry.groups(count, height),
                strip_groups(&patchwork_design_theme::chat::turns::strip_positions(
                    count, height
                )),
            );
        }
    }

    #[test]
    fn rail_label_tracks_turn_count_and_text() {
        let mut label = super::RailLabel::default();
        assert_eq!(label.get(0, 2, "**first**"), "Turn 1 of 2: first");
        assert_eq!(label.get(1, 2, "**first**"), "Turn 2 of 2: first");
        assert_eq!(label.get(1, 3, "**first**"), "Turn 2 of 3: first");
        assert_eq!(label.get(1, 3, "second"), "Turn 2 of 3: second");
        assert_eq!(label.get(1, 3, ""), "Turn 2 of 3: message");
    }

    #[test]
    fn strip_visibility_matches_turn_rows_including_gaps() {
        for starts in [&[][..], &[0, 4, 9, 15][..], &[3, 3, 10][..]] {
            for first in 0..18 {
                for last in 0..18 {
                    assert_eq!(
                        super::has_visible_turn(starts, first, last),
                        starts.iter().any(|&row| row >= first && row <= last),
                    );
                }
            }
        }
    }

    /// A view holding a rail over a chat of `turns` turns, as the chat screen does.
    struct Host {
        rail: Rail,
        messages: Vec<Message>,
        /// The pans the transcript under the rail was told of.
        scrolled: Rc<Cell<usize>>,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
            let view = f32::from(window.viewport_size().height);
            let turns = turns_of(&self.messages);
            let rail = self
                .rail
                .render(&turns, None, view, &Theme::dark())
                .map(|(rail, _)| rail);
            self.rail.sync(cx);
            let scrolled = Rc::clone(&self.scrolled);
            div()
                .id("transcript")
                .size_full()
                .relative()
                .on_scroll(move |_, _, _| scrolled.set(scrolled.get() + 1))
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

    #[gpui::test]
    fn a_pan_on_the_transcript_scrolls_it_and_leaves_the_pill_out(cx: &mut TestAppContext) {
        let (host, cx) = host(5, cx);
        host.update(cx, |host, cx| {
            host.rail.show();
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let (x, y) = (f32::from(size.width) / 3., f32::from(size.height) / 2.);
        touch(cx, TouchPhase::Started, x, y);
        touch(cx, TouchPhase::Moved, x, y - 60.);
        touch(cx, TouchPhase::Moved, x, y - 120.);
        touch(cx, TouchPhase::Ended, x, y - 120.);
        host.read_with(cx, |host, _| {
            assert!(host.rail.is_out());
            assert!(host.scrolled.get() > 0);
        });
    }

    #[gpui::test]
    fn the_pill_stays_out_after_a_tap_beside_it(cx: &mut TestAppContext) {
        let (host, cx) = host(5, cx);
        host.update(cx, |host, cx| {
            host.rail.show();
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let (x, y) = (f32::from(size.width) / 3., f32::from(size.height) / 2.);
        touch(cx, TouchPhase::Started, x, y);
        touch(cx, TouchPhase::Ended, x, y);
        assert!(host.read_with(cx, |host, _| host.rail.is_out()));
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

    struct SweepHost {
        rail: Rail,
        messages: Vec<Message>,
        scrolled: Rc<Cell<usize>>,
        covered: bool,
    }

    impl Render for SweepHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
            let view = f32::from(window.viewport_size().height);
            let turns = turns_of(&self.messages);
            let rail = self
                .rail
                .render(&turns, None, view, &Theme::dark())
                .map(|(rail, _)| rail);
            let me = cx.entity().downgrade();
            let sweep = rail.is_some().then(|| {
                let on_update = me.clone();
                let on_open = me.clone();
                let on_close = me;
                self.rail.sweep(
                    move |_, cx| {
                        let _ = on_update.update(cx, |_, cx| cx.notify());
                    },
                    move |_, cx| {
                        let _ = on_open.update(cx, |this, cx| {
                            this.rail.show();
                            cx.notify();
                        });
                    },
                    move |_, cx| {
                        let _ = on_close.update(cx, |this, cx| {
                            this.rail.dismiss();
                            cx.notify();
                        });
                    },
                )
            });
            self.rail.sync(cx);
            let scrolled = Rc::clone(&self.scrolled);
            div()
                .id("transcript")
                .size_full()
                .relative()
                .on_scroll(move |_, _, _| scrolled.set(scrolled.get() + 1))
                .children(sweep)
                .children(rail)
                .children(self.covered.then(|| div().absolute().inset_0().occlude()))
        }
    }

    fn sweep_host(
        turns: usize,
        cx: &mut TestAppContext,
    ) -> (Entity<SweepHost>, &mut VisualTestContext) {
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
        cx.add_window_view(|_, cx| SweepHost {
            rail: Rail::new(cx),
            messages,
            scrolled: Rc::default(),
            covered: false,
        })
    }

    #[gpui::test]
    fn right_edge_leftward_swipe_pulls_teardrop_and_opens_rail(cx: &mut TestAppContext) {
        let (host, cx) = sweep_host(5, cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let right = f32::from(size.width) - 12.;
        let y = f32::from(size.height) / 2.;

        touch(cx, TouchPhase::Started, right, y);
        touch(cx, TouchPhase::Moved, right - 36., y);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let mid_pull = host.read_with(cx, |h, _| h.rail.live_pull.get());
        assert!(mid_pull.is_some_and(|p| p > 0. && p < 1.));
        assert!(!host.read_with(cx, |h, _| h.rail.is_out()));

        touch(cx, TouchPhase::Moved, right - 90., y);
        touch(cx, TouchPhase::Ended, right - 90., y);
        host.read_with(cx, |h, _| {
            assert!(h.rail.is_out());
            assert!(h.rail.live_pull.get().is_none());
            assert_eq!(h.scrolled.get(), 0);
        });
    }

    #[gpui::test]
    fn short_right_edge_swipe_retracts_and_keeps_rail_closed(cx: &mut TestAppContext) {
        let (host, cx) = sweep_host(5, cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let right = f32::from(size.width) - 12.;
        let y = f32::from(size.height) / 2.;

        touch(cx, TouchPhase::Started, right, y);
        touch(cx, TouchPhase::Moved, right - 24., y);
        touch(cx, TouchPhase::Ended, right - 24., y);
        host.read_with(cx, |h, _| {
            assert!(!h.rail.is_out());
            assert!(h.rail.live_pull.get().is_none());
        });
    }

    #[gpui::test]
    fn rail_swipe_can_reverse_after_reaching_its_limit(cx: &mut TestAppContext) {
        let (host, cx) = sweep_host(5, cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let right = f32::from(size.width) - 12.;
        let y = f32::from(size.height) / 2.;

        touch(cx, TouchPhase::Started, right, y);
        touch(cx, TouchPhase::Moved, right - 36., y);
        touch(cx, TouchPhase::Moved, right - 200., y);
        touch(cx, TouchPhase::Moved, right - 240., y);
        assert_eq!(host.read_with(cx, |h, _| h.rail.live_pull.get()), Some(1.));
        touch(cx, TouchPhase::Moved, right - 24., y);
        assert!(host.read_with(cx, |h, _| h.rail.live_pull.get().is_some_and(|p| p < 1.)));
        touch(cx, TouchPhase::Ended, right - 24., y);
        assert!(!host.read_with(cx, |h, _| h.rail.is_out()));
    }

    #[gpui::test]
    fn vertical_pan_near_right_edge_scrolls_transcript_without_opening_rail(
        cx: &mut TestAppContext,
    ) {
        let (host, cx) = sweep_host(5, cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let right = f32::from(size.width) - 16.;
        let y = f32::from(size.height) / 2.;

        touch(cx, TouchPhase::Started, right, y);
        touch(cx, TouchPhase::Moved, right, y - 80.);
        touch(cx, TouchPhase::Ended, right, y - 80.);
        host.read_with(cx, |h, _| {
            assert!(!h.rail.is_out());
            assert!(h.scrolled.get() > 0);
        });
    }

    #[gpui::test]
    fn rightward_swipe_on_open_rail_dismisses_it(cx: &mut TestAppContext) {
        let (host, cx) = sweep_host(5, cx);
        host.update(cx, |h, cx| {
            h.rail.show();
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let near_rail = f32::from(size.width) - 48.;
        let y = f32::from(size.height) / 2.;

        touch(cx, TouchPhase::Started, near_rail, y);
        touch(cx, TouchPhase::Moved, near_rail + 72., y);
        touch(cx, TouchPhase::Ended, near_rail + 72., y);
        host.read_with(cx, |h, _| {
            assert!(!h.rail.is_out());
            assert!(h.rail.live_pull.get().is_none());
        });
    }

    #[gpui::test]
    fn right_edge_swipe_under_a_covering_layer_leaves_rail_closed(cx: &mut TestAppContext) {
        let (host, cx) = sweep_host(5, cx);
        host.update(cx, |h, cx| {
            h.covered = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let size = cx.update(|window, _| window.viewport_size());
        let right = f32::from(size.width) - 12.;
        let y = f32::from(size.height) / 2.;

        touch(cx, TouchPhase::Started, right, y);
        touch(cx, TouchPhase::Moved, right - 90., y);
        touch(cx, TouchPhase::Ended, right - 90., y);
        host.read_with(cx, |h, _| {
            assert!(!h.rail.is_out());
            assert!(h.rail.live_pull.get().is_none());
        });
    }

    #[gpui::test]
    fn rail_sweep_registers_right_edge_gesture_exclusion(cx: &mut TestAppContext) {
        let recorded = Rc::new(Cell::new(None));
        let sink = Rc::clone(&recorded);
        cx.update(|cx| {
            patchwork_mobile_shared::set_gesture_exclusion(move |rect| sink.set(rect), cx);
        });
        let (_host, cx) = sweep_host(5, cx);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let viewport = cx.update(|window, _| window.viewport_size());
        let strip = recorded
            .get()
            .expect("rail sweep should register an exclusion rect");
        assert!((f32::from(strip.right()) - f32::from(viewport.width)).abs() < 1.);
        assert!((f32::from(strip.size.width) - super::EXCLUSION_WIDTH).abs() < 1.);
        assert!(f32::from(strip.size.height) > 0.);
    }

    #[test]
    fn the_morph_lands_on_the_resting_pill_and_moves_without_jumps() {
        let (anchor, center, tall) = (120., 300., 260.);
        assert_eq!(super::morph(0., anchor, center, tall), None);
        let rest = super::morph(1., anchor, center, tall);
        assert!(rest.is_some_and(|shape| {
            (shape.top - (center - tall / 2.)).abs() < 1e-3
                && (shape.h - tall).abs() < 1e-3
                && (shape.w - super::PILL).abs() < 1e-3
                && (shape.gap - super::MARGIN).abs() < 1e-3
                && shape.neck == 0.
        }));
        let mut last = super::morph(0.01, anchor, center, tall);
        for step in 2..=1000 {
            #[expect(clippy::cast_precision_loss, reason = "a small step count")]
            let next = super::morph(step as f32 / 1000., anchor, center, tall);
            if let (Some(a), Some(b)) = (last, next) {
                assert!((a.top - b.top).abs() < 2.);
                assert!((a.h - b.h).abs() < 2.);
                assert!((a.w - b.w).abs() < 1.);
                assert!((a.gap - b.gap).abs() < 1.);
            }
            last = next;
        }
    }
}
