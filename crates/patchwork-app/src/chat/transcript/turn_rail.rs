//! A strip per turn down the transcript's right edge, on Quilt's slider.
//!
//! The rail is a vertical slider over the chat's turns: its value is the turn being read, so a
//! click, a drag or an arrow key scrolls the transcript to a turn. The strips of the turns on
//! screen are lit, the ones near the pointer widen, and the turn under it shows a preview of its
//! message and reply.
//!
//! A chat with more turns than the rail has room for draws an even ladder of strips, each
//! standing for the turns that fall on it. The turn being read has the widest lit strip; no
//! other turn is set apart.

use crate::window::Workspace;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use quilt::slider_base::{Slider, SliderEvent, SliderIndicator, SliderState, SliderThumb, SliderTrack};
use gpui::{
    App, Axis, BoxShadow, Div, Entity, FocusHandle, FontWeight, Hsla, KeyDownEvent, ListOffset,
    Stateful, Window, deferred, div, point, prelude::*, px,
};
use patchwork_client::local::core::chats::Message;
use patchwork_ui::chat::{
    turns::preview_text, turns::starts_turn, turns::strip_positions, turns::turns_of,
};

use patchwork_ui::{Theme, fs_md, fs_sm, fs_xs, radius_lg};

/// Pixels between two strips, until the rail would pass its maximum height.
const SPACING: f32 = 16.;
const MIN_RUN: f32 = 64.;
/// Fewer turns than this need no rail.
const MIN_TURNS: usize = 2;
/// Room the rail leaves above and below it.
const ROOM: f32 = 128.;
/// How far below the transcript's top a chosen turn lands.
const VIEW_OFFSET: f32 = 24.;
const PILL: f32 = 36.;
const PAD: f32 = 12.;
const MARGIN: f32 = 16.;
const SHORT: f32 = 8.;
const LONG: f32 = 14.;
const HELD: f32 = 22.;
const THICK: f32 = 3.;
const PILL_FILL: f32 = 0.55;
const CARD_FILL: f32 = 0.85;

/// The rail's slider, the turn under the pointer, and the rows its turns start at.
pub struct RailState {
    hover: Option<usize>,
    focus: FocusHandle,
    /// Counts turns from the newest, as a vertical slider has its lowest value at the bottom.
    slider: Entity<SliderState>,
    /// The row each turn starts at, as last drawn, for the slider's value to scroll to.
    rows: RefCell<Rc<[usize]>>,
    /// The turn the slider last scrolled to, so a drag over one turn scrolls once.
    sent: Option<usize>,
    /// Whether the pointer holds the slider, which then keeps its value from the scroll.
    held: bool,
    /// The rows last seen in view, for a frame where the list cannot say.
    seen: Cell<Option<(usize, usize)>>,
}

impl RailState {
    pub fn new(cx: &mut App) -> Self {
        Self {
            hover: None,
            focus: cx.focus_handle().tab_index(0).tab_stop(true),
            slider: cx.new(|_| SliderState::new().min(0.).max(1.).step(1.)),
            rows: RefCell::new(Rc::from([])),
            sent: None,
            held: false,
            seen: Cell::new(None),
        }
    }

    /// Forgets the turn under the pointer and the one scrolled to, which belong to the chat just
    /// left.
    pub fn clear(&mut self) {
        self.hover = None;
        self.sent = None;
        self.held = false;
        self.seen.set(None);
    }
}

/// The slider value of turn `turn` of `count`, and the turn of a value: the newest turn is 0.
fn flipped(at: usize, count: usize) -> usize {
    count.saturating_sub(1).saturating_sub(at)
}

/// Whether the chat has a rail: turns enough, and a transcript tall enough to hold one.
///
/// The
/// transcript leaves room for it from this. A list just handed over has no height yet, which
/// counts as tall enough, so the room stays while the rail skips that frame.
pub fn has_rail(w: &Workspace, rows: &[&Message]) -> bool {
    let view = f32::from(w.transcript.list.viewport_bounds().size.height);
    (view == 0. || view - ROOM - 2. * PAD >= MIN_RUN)
        && rows
            .iter()
            .filter(|m| starts_turn(m))
            .nth(MIN_TURNS - 1)
            .is_some()
}

impl Workspace {
    /// Scrolls the transcript so the turn's row sits just below its top.
    pub(crate) fn jump_to_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let item = self.item_of(row);
        self.transcript.list.scroll_to(ListOffset {
            item_ix: item,
            offset_in_item: px(0.),
        });
        // The gap above the turn comes out of the row before it, which the list measures only
        // once the frame after this one has laid out around the turn.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |w, _, cx| {
                w.transcript.list.scroll_by(px(-VIEW_OFFSET));
                cx.notify();
            });
        });
        cx.notify();
    }

    pub(crate) fn step_turn(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = &self.chat else {
            return;
        };
        let shown: Vec<&Message> = chat
            .messages
            .iter()
            .map(std::sync::Arc::as_ref)
            .filter(|m| !m.queued)
            .collect();
        let starts: Vec<usize> = turns_of(&shown).iter().map(|turn| turn.index).collect();
        let Some((first, last)) = rows_in_view(self).or(self.transcript.rail.seen.get()) else {
            return;
        };
        let view = &self.transcript.list;
        let line = view.viewport_bounds().top() + px(VIEW_OFFSET);
        let top_of = |row: usize| view.bounds_for_item(self.item_of(row)).map(|b| b.top());
        let target = if forward {
            starts.iter().copied().find(|&row| {
                row > last || (row >= first && top_of(row).is_some_and(|top| top > line + px(1.)))
            })
        } else {
            starts.iter().rev().copied().find(|&row| {
                row < first || (row <= last && top_of(row).is_some_and(|top| top < line - px(1.)))
            })
        };
        if let Some(row) = target {
            self.jump_to_row(row, window, cx);
        }
    }

    /// Scrolls to the turn the rail's slider is moved to, by the pointer or the keys.
    pub(crate) fn watch_rail_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slider = self.transcript.rail.slider.clone();
        cx.subscribe_in(&slider, window, |w, _, event: &SliderEvent, window, cx| {
            let (value, released) = match event {
                SliderEvent::Change(value) => (value.end(), false),
                SliderEvent::Release(value) => (value.end(), true),
            };
            let rows = Rc::clone(&w.transcript.rail.rows.borrow());
            let turn = flipped(value.round() as usize, rows.len());
            w.transcript.rail.held = !released;
            if w.transcript.rail.sent != Some(turn)
                && let Some(&row) = rows.get(turn)
            {
                w.transcript.rail.sent = Some(turn);
                w.jump_to_row(row, window, cx);
            }
            if released {
                w.transcript.rail.sent = None;
                cx.notify();
            }
        })
        .detach();
    }
}

/// The rows that reach into the transcript's view, first and last, from its last layout.
fn rows_in_view(w: &Workspace) -> Option<(usize, usize)> {
    let list = &w.transcript.list;
    let view = list.viewport_bounds();
    let mut seen: Option<(usize, usize)> = None;
    let items = &w.transcript.rows.1;
    for (item, at) in items
        .iter()
        .enumerate()
        .skip(list.logical_scroll_top().item_ix)
    {
        let row = at.message;
        let Some(bounds) = list.bounds_for_item(item) else {
            break;
        };
        let top = bounds.top();
        if top >= view.bottom() {
            break;
        }
        if top + bounds.size.height.max(px(1.)) > view.top() {
            seen = Some((seen.map_or(row, |(first, _)| first), row));
        }
    }
    seen
}

/// The rows in view: `fresh` from the list's last layout, or while the list is `past_end`, the
/// rows seen before.
///
/// A list following its end that is scrolled on down puts its scroll top past its last row for a
/// frame, and has no rows in view until it lays out again; the rows before still stand then.
fn seen_rows(
    fresh: Option<(usize, usize)>,
    past_end: bool,
    last: Option<(usize, usize)>,
) -> Option<(usize, usize)> {
    fresh.or(last.filter(|_| past_end))
}

/// The first turn that starts in view, or else the one being read above it.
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

/// The turn the pointer is over, `y` down a rail of `height`: every turn has its own place, even
/// where several share a strip.
fn turn_at(y: f32, height: f32, count: usize) -> usize {
    let progress = (y / height.max(1.)).clamp(0., 1.);
    (progress * count.saturating_sub(1) as f32).round() as usize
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

fn strip<E: Styled>(el: E, length: f32, y: f32, thick: f32, color: Hsla) -> E {
    el.absolute()
        .left(px(((PILL - 2. - length) / 2.).round()))
        .top(px(PAD - 1. + y - (thick / 2.).floor()))
        .w(px(length))
        .h(px(thick))
        .rounded_full()
        .bg(color)
}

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

/// The chat's turn rail, or `None` for a chat with too few turns or a transcript too short.
pub fn turn_rail(
    w: &Workspace,
    rows: &[&Message],
    t: &Theme,
    window: &Window,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    let turns = turns_of(rows);
    let count = turns.len();
    let bounds = w.transcript.list.viewport_bounds();
    let view = f32::from(bounds.size.height);
    // A list just handed over has no height until it is laid out.
    if !has_rail(w, rows) || view == 0. {
        return None;
    }
    let max_run = view - ROOM - 2. * PAD;
    if max_run < MIN_RUN {
        return None;
    }
    let run = ((count - 1) as f32 * SPACING)
        .max(MIN_RUN)
        .min(max_run)
        .floor();
    let tall = run + 2. * PAD;
    let top = ((view - tall) / 2.).max(0.).round();
    let past_end = w.transcript.list.logical_scroll_top().item_ix >= w.transcript.rows.1.len();
    let seen = seen_rows(rows_in_view(w), past_end, w.transcript.rail.seen.get());
    w.transcript.rail.seen.set(seen);
    let starts: Rc<[usize]> = turns.iter().map(|turn| turn.index).collect();
    let current = current_turn(&starts, seen);
    let rail = &w.transcript.rail;
    *rail.rows.borrow_mut() = Rc::clone(&starts);

    // The slider stands at the turn being read, unless the pointer holds it somewhere else.
    let slider = rail.slider.clone();
    let (max, value) = (
        (count - 1) as f32,
        flipped(current.unwrap_or(0), count) as f32,
    );
    let state = slider.read(cx);
    // Whole numbers both, so half a turn apart is a different turn.
    let differs = |a: f32, b: f32| (a - b).abs() > 0.5;
    if differs(state.max_value(), max) || (!rail.held && differs(state.value().end(), value)) {
        let held = rail.held;
        slider.update(cx, |state, _| {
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

    let focused = rail.focus.is_focused(window) && window.last_input_was_keyboard();
    let tops = strip_positions(count, run);
    let shown = rail
        .hover
        .or(current.filter(|_| focused))
        .filter(|&i| i < count);
    let named = shown.or(current).unwrap_or(0);
    let label = format!(
        "Jump to turn {} of {count}: {}",
        named + 1,
        preview_text(turns[named].ask).unwrap_or_else(|| "message".into())
    );

    let groups = strip_groups(&tops);
    let group_of = |turn: usize| {
        groups
            .iter()
            .position(|&(from, to, _)| from <= turn && turn <= to)
    };
    let (shown_group, current_group) = (shown.and_then(group_of), current.and_then(group_of));
    let mut thumb = None;
    let mut strips: Vec<Div> = Vec::new();
    for (n, &(from, to, y)) in groups.iter().enumerate() {
        let distance = shown_group.map(|s| s.abs_diff(n));
        let is_current = current_group == Some(n);
        let length = match distance {
            Some(0) => HELD,
            Some(1) => f32::midpoint(HELD, LONG),
            Some(2) => LONG,
            _ if is_current => LONG,
            _ => SHORT,
        };
        // A strip is no thicker than half the room it has, so packed strips stay apart.
        let room = [n.checked_sub(1), Some(n + 1)]
            .into_iter()
            .flatten()
            .filter_map(|other| groups.get(other))
            .map(|other| (other.2 - y).abs())
            .fold(SPACING, f32::min);
        let thick = (room / 2.).floor().clamp(1., THICK);
        let lit = seen.is_some_and(|(first, last)| {
            starts[from..=to]
                .iter()
                .any(|&row| row >= first && row <= last)
        });
        let color = if lit || distance == Some(0) {
            t.text.opacity(0.9)
        } else {
            t.text_subtle
        };
        if is_current {
            // The slider's thumb is the strip of the turn being read.
            thumb = Some(strip(
                SliderThumb::new(&slider).axis(Axis::Vertical),
                length,
                y,
                thick,
                color,
            ));
        } else {
            strips.push(strip(div(), length, y, thick, color));
        }
    }

    let card_w = (f32::from(bounds.size.width) - PILL - MARGIN * 3.).clamp(160., 384.);
    let preview = shown.map(|index| {
        let turn = &turns[index];
        div()
            .absolute()
            .right(px(PILL + MARGIN))
            .top(px(PAD + tops[index]))
            .h(px(0.))
            .flex()
            .flex_col()
            .map(|d| {
                if index == 0 {
                    d.justify_start()
                } else if index == count - 1 {
                    d.justify_end()
                } else {
                    d.justify_center()
                }
            })
            .child(
                glass(div().flex_none().w(px(card_w)), CARD_FILL, t)
                    .rounded(px(radius_lg()))
                    .px(px(16.))
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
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
                    })),
            )
    });

    let rail_top = bounds.top() + px(top + PAD);
    let keys = slider.clone();
    Some(
        glass(
            div()
                .id("turn-rail")
                .absolute()
                .top(px(top))
                .right(px(MARGIN))
                .w(px(PILL))
                .h(px(tall))
                .rounded_full(),
            PILL_FILL,
            t,
        )
        .when(focused, |d| d.border_color(patchwork_ui::border_focus()))
        .on_mouse_move(cx.listener(move |w, e: &gpui::MouseMoveEvent, _, cx| {
            let index = turn_at(f32::from(e.position.y - rail_top), run, count);
            if w.transcript.rail.hover != Some(index) {
                w.transcript.rail.hover = Some(index);
                cx.notify();
            }
        }))
        .on_hover(cx.listener(|w, hovered: &bool, _, cx| {
            if !hovered {
                w.transcript.rail.hover = None;
                cx.notify();
            }
        }))
        // Home is the chat's first turn and End its last, which a vertical slider, lowest
        // value at the bottom, has the other way round.
        .capture_key_down(move |e: &KeyDownEvent, window, cx| {
            if e.keystroke.modifiers.modified() {
                return;
            }
            let delta = match e.keystroke.key.as_str() {
                "home" => max,
                "end" => -max,
                _ => return,
            };
            keys.update(cx, |state, cx| state.step_thumb(false, delta, window, cx));
            cx.stop_propagation();
        })
        .child(
            Slider::new(&slider)
                .vertical()
                .cursor_pointer()
                .accessibility_label(label)
                .track_focus(&rail.focus)
                .absolute()
                .inset_0()
                .child(
                    SliderTrack::new(&slider)
                        .axis(Axis::Vertical)
                        .absolute()
                        .inset_0()
                        .cursor_pointer()
                        .child(
                            SliderIndicator::new(&slider)
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(PAD - 1.))
                                .h(px(run)),
                        )
                        .children(strips)
                        .children(thumb),
                ),
        )
        .children(preview.map(|card| deferred(card).with_priority(1))),
    )
}
