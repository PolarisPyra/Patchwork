//! The transcript: the open chat's messages in a list that draws only what is in view.

// Rust guideline compliant 2026-11-28

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::ActiveTheme as _;
use gpui::component::marker::{Marker, MarkerContent, MarkerVariant};
use gpui::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui::component::IconName;
use crate::prelude::*;
use patchwork_client::AppState;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, Div, Role, SharedString, Window, div, ease_out_quint,
    prelude::*, px,
};
use patchwork_client::local::core::orchestration::{Upkeep, upkeep};
use patchwork_client::local::core::chats::{Message, MessageStatus, Part, Role as MessageRole, Chat};

use patchwork_design_theme::{fs_xs, Theme};
use patchwork_design_theme::text::format_tokens;
use crate::window::{is_busy};

use crate::panes::PaneId;
use super::reply::{is_open, pieces_of, reply_piece};
use patchwork_design_theme::chat::turn_contents::{Compaction, StepPlan};
use super::view_state::TranscriptList;
use super::{turn_rail, user_message};

/// The key of the part of a reply's text step `step` that starts at byte `from`, under which find
/// in chat searches and marks it.
pub(crate) fn text_key(id: &str, step: usize, from: usize) -> SharedString {
    SharedString::from(match from {
        0 => format!("{id}-{step}"),
        from => format!("{id}-{step}-{from}"),
    })
}

/// What one item of the transcript's list draws. A reply is cut into pieces, so a frame lays out
/// only the pieces in view, not every step of a long reply.
#[derive(Clone, Copy, PartialEq)]
pub enum Piece {
    /// A whole message: the user's, a compacted divider, or a reply that only clears the goal.
    Whole,
    /// A reply's head line: "Working for 12s", or its fold.
    Head,
    /// A reply's step `step`; of a group of calls, calls `from..to`; of a long text, its bytes
    /// `from..to`.
    Step { step: usize, from: usize, to: usize },
    /// What sits under a reply's steps: its files, notices and actions.
    Foot,
}

/// One item of the transcript's list: a piece of the shown message at `message`.
#[derive(Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub message: usize,
    pub piece: Piece,
}

/// The pieces a shown message was last cut into, and what they were cut from.
pub struct Pieces {
    id: String,
    /// The message they were cut from, kept so that one changed since is a different allocation.
    /// A reply still streaming keeps none: it changes in place, and is cut again once its plan
    /// no longer fits it.
    of: Option<Arc<Message>>,
    /// Whether the reply's steps were open.
    open: bool,
    toggles: u64,
    cut: Vec<Piece>,
    plan: Option<StepPlan>,
}

/// Where the steps of the shown message `m` are, while that still reads `m`.
pub(crate) fn plan_for<'a>(w: &'a crate::ChatUi, m: &Message, notes: bool) -> Option<&'a StepPlan> {
    w.transcript
        .pieces
        .iter()
        .rev()
        .find(|p| p.id == m.id)?
        .plan
        .as_ref()
        .filter(|plan| plan.fits(m, notes))
}

const BUBBLE_ENTER: Duration = Duration::from_millis(240);
const BUBBLE_RISE: f32 = 12.;
const PIECE_ENTER: Duration = Duration::from_millis(200);
const PIECE_RISE: f32 = 6.;
const JUMP_ENTER: Duration = Duration::from_millis(180);

fn arrival_is_recent(
    entered: &HashMap<String, Instant>,
    id: &str,
    role: MessageRole,
    now: Instant,
) -> bool {
    let duration = if role == MessageRole::User {
        BUBBLE_ENTER
    } else {
        PIECE_ENTER
    };
    entered
        .get(id)
        .is_some_and(|at| now.saturating_duration_since(*at) < duration)
}

fn track_transcript_arrivals(
    seen: &mut HashSet<String>,
    entered: &mut HashMap<String, Instant>,
    primed: &mut bool,
    messages: &[Arc<Message>],
    same_chat: bool,
    expect_new: bool,
    now: Instant,
) {
    if !same_chat {
        seen.clear();
        entered.clear();
        *primed = expect_new;
    }
    entered.retain(|_, at| now.saturating_duration_since(*at) < BUBBLE_ENTER);
    let visible = messages.iter().filter(|m| !m.queued);
    if !*primed {
        let mut any = false;
        for m in visible {
            seen.insert(m.id.clone());
            any = true;
        }
        if any {
            *primed = true;
        }
        return;
    }
    for m in visible {
        if !seen.contains(&m.id) {
            seen.insert(m.id.clone());
            entered.insert(m.id.clone(), now);
        }
    }
}

/// Keeps the transcript's list in step with the open chat.
///
/// Another chat starts over at its end, items that arrive or go are spliced in, and the last item
/// and the last piece of any reply still streaming are measured again, since they can grow out of
/// sight.
pub fn sync_transcript<W: ChatWindow>(w: &mut W, cx: &gpui::App) {
    let notes = w.shows_notes(cx);
    let w: &mut crate::ChatUi = w;
    let Some(chat) = &w.chat else {
        return;
    };
    let same_chat = w.transcript.rows.0.as_deref() == Some(chat.id.as_str());
    let expect_new = if same_chat {
        false
    } else {
        w.transcript.expect_new_chat.take().as_deref() == Some(chat.id.as_str())
    };
    let resumed = !same_chat && w.transcript.resume(&chat.id);
    track_transcript_arrivals(
        &mut w.transcript.seen_messages,
        &mut w.transcript.entered_messages,
        &mut w.transcript.primed,
        &chat.messages,
        same_chat,
        expect_new,
        Instant::now(),
    );
    let mut cut = std::mem::take(&mut w.transcript.pieces);
    if !same_chat && !resumed {
        cut.clear();
    }
    let mut changed = false;
    let mut streaming = Vec::new();
    let mut shown = 0;
    w.transcript.shown.clear();
    for (i, (at, m)) in chat
        .messages
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.queued)
        .enumerate()
    {
        shown = i + 1;
        w.transcript.shown.push(at);
        let live = m.is_streaming();
        if live {
            streaming.push(i);
        }
        let open = m.role != MessageRole::User && is_open(w, m);
        let kept = cut.get(i).is_some_and(|c| {
            c.open == open
                && c.toggles == w.transcript.work_toggles
                && match &c.of {
                    Some(of) => Arc::ptr_eq(of, m),
                    None => {
                        live && c.id == m.id && c.plan.as_ref().is_some_and(|p| p.fits(m, notes))
                    }
                }
        });
        if kept {
            continue;
        }
        let (pieces, plan) = if m.role == MessageRole::User {
            (vec![Piece::Whole], None)
        } else {
            let (pieces, plan) = pieces_of(w, notes, m);
            (pieces, Some(plan))
        };
        changed |= cut.get(i).is_none_or(|c| c.id != m.id || c.cut != pieces);
        let next = Pieces {
            id: m.id.clone(),
            of: (!live).then(|| Arc::clone(m)),
            open,
            toggles: w.transcript.work_toggles,
            cut: pieces,
            plan,
        };
        match cut.get_mut(i) {
            Some(c) => *c = next,
            None => cut.push(next),
        }
    }
    changed |= cut.len() != shown;
    cut.truncate(shown);
    let list = w.transcript.list.clone();
    if resumed {
        list.jump_to_end();
        w.transcript.rail.clear();
    }
    if (same_chat || resumed) && !changed {
        let old = &w.transcript.rows.1;
        // Rows are in message order, so a message's last piece is found without a walk.
        let last_of = |message: usize| old.partition_point(|r| r.message <= message).checked_sub(1);
        for i in streaming
            .into_iter()
            .filter_map(last_of)
            .chain(old.len().checked_sub(1))
        {
            list.remeasure_items(i..i + 1);
        }
        w.transcript.pieces = cut;
        return;
    }
    let rows: Vec<Row> = cut
        .iter()
        .enumerate()
        .flat_map(|(message, c)| {
            c.cut.iter().map(move |&piece| Row {
                id: c.id.clone(),
                message,
                piece,
            })
        })
        .collect();
    if same_chat || resumed {
        let old = &w.transcript.rows.1;
        let same = old.iter().zip(&rows).take_while(|(a, b)| a == b).count();
        let tail = old[same..]
            .iter()
            .rev()
            .zip(rows[same..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        list.splice(same..old.len() - tail, rows.len() - same - tail);
    } else {
        // Only the rows in view are laid out, from the end, so a long chat opens in one frame;
        // the rest are measured for the scrollbar over the frames after.
        list.reset(rows.len());
        w.transcript.rail.clear();
    }
    w.transcript.rows = (Some(chat.id.clone()), rows);
    w.transcript.pieces = cut;
}

/// The window's message list methods, for any [`ChatWindow`].
pub trait MessageListExt: ChatWindow {
    /// The first item of the shown message at `message` in the transcript's list.
    fn item_of(&self, message: usize) -> usize {
        self.transcript
            .rows
            .1
            .iter()
            .position(|r| r.message == message)
            .unwrap_or(message)
    }

    /// The item that draws the text `key` of the shown message at `message`: the piece with
    /// that text, or the message's first piece when the text is folded away.
    fn item_of_text(&self, message: usize, key: &str) -> usize {
        let Some(m) = self
            .chat
            .as_ref()
            .and_then(|t| t.messages.iter().filter(|m| !m.queued).nth(message))
        else {
            return self.item_of(message);
        };
        self.transcript
            .rows
            .1
            .iter()
            .position(|r| {
                r.message == message
                    && matches!(r.piece, Piece::Step { step, from, .. }
                        if text_key(&m.id, step, from) == key)
            })
            .unwrap_or_else(|| self.item_of(message))
    }
}

impl<W: ChatWindow> MessageListExt for W {}

/// The state of a `/compact`, read from the reply after it.
fn compaction_state(reply: Option<&Message>, busy: bool) -> Compaction {
    // A /compact sent during a turn compacts where the turn is, and the turn's reply streams on
    // once it is done.
    let went_on = |r: &Message| {
        r.parts
            .iter()
            .position(|p| matches!(p, Part::Compaction { .. }))
            .is_some_and(|at| at + 1 < r.parts.len())
    };
    if reply.is_some_and(went_on) {
        return Compaction::Compacted;
    }
    match reply {
        Some(r) if r.is_streaming() => Compaction::Compacting,
        None if busy => Compaction::Compacting,
        None => Compaction::Stopped,
        Some(r)
            if matches!(
                r.status,
                MessageStatus::Error | MessageStatus::Cancelled | MessageStatus::Interrupted
            ) =>
        {
            Compaction::Stopped
        }
        Some(_) => Compaction::Compacted,
    }
}

fn compacted_divider(
    row: SharedString,
    state: Compaction,
    before: Option<u64>,
    top: bool,
    t: &Theme,
) -> gpui::Stateful<Div> {
    div()
        .id(row.clone())
        .px_6()
        .when(top, |d| d.pt(px(TOP_GAP)))
        .child(div().pb_5().child(compaction_marker(row, state, before, t)))
}

/// The line across the transcript where the context was compacted, or is being compacted, with
/// the tokens it held before when known.
pub(crate) fn compaction_marker(
    id: SharedString,
    state: Compaction,
    before: Option<u64>,
    t: &Theme,
) -> Marker {
    let text = match state {
        Compaction::Compacting => "Compacting context".to_string(),
        Compaction::Stopped => {
            "Compaction stopped · context unchanged, send /compact to try again".to_string()
        }
        Compaction::Compacted => match before {
            Some(was) => format!("Context compacted · was {} tokens", format_tokens(was)),
            None => "Context compacted".to_string(),
        },
    };
    Marker::new()
        .id(id)
        .role(Role::Status)
        .with_variant(MarkerVariant::Separator)
        .loading(state == Compaction::Compacting)
        .text_size(px(fs_xs()))
        .text_color(t.text_muted)
        .content(MarkerContent::new().text(text))
}

/// Chat `chat`'s transcript. Drawn for `pane` out
/// of focus, its rows are drawn with that pane's chat standing in for the open one, and it has no
/// turn rail.
pub fn transcript<W: ChatWindow>(
    w: &W,
    pane: Option<PaneId>,
    chat: &Chat,
    t: &Theme,
    window: &Window,
    cx: &mut Context<W>,
) -> Div {
    // One still queued is waiting above the composer, not a row here.
    let shown: Vec<&Message> = chat
        .messages
        .iter()
        .map(Arc::as_ref)
        .filter(|m| !m.queued)
        .collect();
    let rail = pane
        .is_none()
        .then(|| turn_rail::turn_rail(w, &shown, t, window, cx))
        .flatten();
    let busy = is_busy(chat);
    // The context size in force just before each row, for a compacted divider to compare against.
    let mut latest = None;
    let mut after_compact = false;
    let before: Vec<Option<u64>> = shown
        .iter()
        .map(|m| {
            let was = latest;
            if m.role == MessageRole::User && upkeep(&m.text) == Some(Upkeep::Compact) {
                after_compact = true;
            } else if after_compact {
                after_compact = false;
                if m.role == MessageRole::Assistant && m.status == MessageStatus::Complete {
                    latest = m
                        .usage
                        .as_ref()
                        .filter(|u| u.context > 0 && (u.input == 0 || u.context < u.input))
                        .map(|u| u.context);
                } else if let Some(usage) = &m.usage {
                    latest = Some(usage.context);
                }
            } else if let Some(usage) = &m.usage {
                latest = Some(usage.context);
            }
            was
        })
        .collect();
    let theme = *t;
    let list = w.transcript.list.clone();
    let render = cx.processor(move |w, i: usize, _, cx| match pane {
        None => transcript_row(w, i, &before, busy, &theme, cx),
        Some(pane) => w
            .in_pane(pane, |w| transcript_row(w, i, &before, busy, &theme, cx))
            .unwrap_or_else(|| gpui::Empty.into_any_element()),
    });
    // The rail's strips reach 44px in from the edge when they widen, so the rows keep clear of
    // them. The room is beside the list, not in it: a list measures its length from its rows.
    let room = if pane.is_none() && turn_rail::has_rail(w, &shown) {
        px(28.)
    } else {
        px(0.)
    };
    let state = list.state().clone();
    let view = cx.entity_id();
    let render = std::rc::Rc::new(render);
    // Over the list and after it, so it has the list's width and this frame's rows to read.
    let measure = gpui::canvas(
        {
            let (list, render) = (list.clone(), std::rc::Rc::clone(&render));
            move |bounds, window, cx| list.measure(bounds.size.width, &*render, window, cx)
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full();
    let rows = gpui::base::ScrollBounce::new(
        if pane.is_none() {
            "transcript-rows"
        } else {
            "pane-transcript-rows"
        },
        &state,
        gpui::list(state.clone(), move |i, window, cx| render(i, window, cx))
            .size_full()
            .min_h_0(),
    )
    // The button to catch up shows and hides as the transcript scrolls.
    .on_scroll(move |_, cx| cx.notify(view));
    // A pane out of focus has no rail, and no button to catch up with its chat.
    let jump = pane
        .is_none()
        .then(|| jump_to_latest(&list, &w.transcript.jump_anim, cx))
        .flatten();
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id("transcript")
                .role(Role::Log)
                .aria_label("Transcript")
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .text_size(px(patchwork_design_theme::fs_md()))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .pr(room)
                        .child(rows)
                        .child(measure)
                        // The whole chat, which Ctrl+A selects.
                        .child(patchwork_design_theme::text::selection::whole_chat()),
                )
                // The scrollbar sits at the transcript's edge and reads every row's measured
                // height, so its thumb shows the chat's real length.
                .vertical_scrollbar(&list)
                .context_menu(text_menu),
        )
        .children(jump)
        .children(rail)
}

/// The button that returns to the newest message, shown while the transcript is scrolled up.
fn jump_to_latest<W: ChatWindow>(
    list: &TranscriptList,
    jump_anim: &std::cell::Cell<(bool, u64)>,
    cx: &mut Context<W>,
) -> Option<AnyElement> {
    let (was_up, seq) = jump_anim.get();
    if !list.is_scrolled_up() {
        if was_up {
            jump_anim.set((false, seq));
        }
        return None;
    }
    let seq = if was_up {
        seq
    } else {
        let next = seq.wrapping_add(1);
        jump_anim.set((true, next));
        next
    };
    let tokens = cx.theme().semantic_tokens();
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_4()
            .flex()
            .justify_center()
            .child(
                div()
                    .relative()
                    .child(
                        patchwork_design_theme::button("transcript-jump-to-latest")
                            .secondary()
                            .icon(IconName::ArrowDown)
                            .tooltip("Jump to latest")
                            .accessibility_label("Jump to latest")
                            .rounded(cx.theme().radius_full())
                            .border_1()
                            .border_color(tokens.colors.border)
                            .bg(tokens.colors.background)
                            .text_color(tokens.colors.foreground)
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.transcript.list.jump_to_end();
                                cx.notify();
                            })),
                    )
                    .with_animation(
                        ("transcript-jump-in", seq),
                        Animation::new(JUMP_ENTER).with_easing(ease_out_quint()),
                        |el, d| el.opacity(d).top(px(8. * (1. - d))),
                    ),
            )
            .into_any_element(),
    )
}

/// The transcript's right-click menu: copy the selected text, or select the whole chat as
/// Ctrl+A does.
fn text_menu(menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    use gpui::base::TextSelection;
    use patchwork_design_theme::text::selection::SelectAllText;
    let empty = !TextSelection::has_selection(window, cx);
    menu.item(
        PopupMenuItem::element(|_, _| copy_item())
            .disabled(empty)
            // What gpui-kit's root copies on Ctrl+C.
            .on_click(|_, window, cx| {
                let text = TextSelection::selected_text(window, cx).trim().to_owned();
                if !text.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                }
            }),
    )
    .item(PopupMenuItem::new("Select all").action(Box::new(SelectAllText)))
}

/// The menu's Copy row. A press anywhere else in the window drops the selection before the click
/// runs, so the row keeps it, as gpui-kit's guide has a control that acts on the selection do.
/// It reaches over the row's side padding, so a press anywhere on the row keeps it.
fn copy_item() -> impl IntoElement {
    use gpui::base::ElementExt as _;
    use gpui::component::Sizable as _;
    div()
        .flex()
        .flex_1()
        .self_stretch()
        .items_center()
        .gap_x_1()
        .mx(gpui::rems(-0.5))
        .px(gpui::rems(0.5))
        .keep_text_selection("transcript-menu-copy")
        .child(gpui::component::Icon::new(IconName::Copy).xsmall())
        .child("Copy")
}

/// The gap above a chat's first message, which keeps it clear of the controls floating over the
/// transcript's top until it scrolls under them.
const TOP_GAP: f32 = 64.;

/// The widest an agent's reply runs, from the chat's start edge.
pub(crate) const REPLY_MAX_W: f32 = 820.;

/// Row `i` of the open chat's transcript, drawn once the list scrolls it into reach.
fn transcript_row<W: ChatWindow>(
    w: &W,
    i: usize,
    before: &[Option<u64>],
    busy: bool,
    t: &Theme,
    cx: &mut Context<W>,
) -> AnyElement {
    let Some(chat) = &w.chat else {
        return gpui::Empty.into_any_element();
    };
    let rows = &w.transcript.rows.1;
    let Some(&Row { message, piece, .. }) = rows.get(i) else {
        return gpui::Empty.into_any_element();
    };
    // The message, with the one before it and the one after.
    let shown_at = |ix: usize| {
        w.transcript
            .shown
            .get(ix)
            .and_then(|&at| chat.messages.get(at))
            .map(Arc::as_ref)
            .filter(|m| !m.queued)
    };
    let previous = message.checked_sub(1).and_then(shown_at);
    let Some(m) = shown_at(message) else {
        return gpui::Empty.into_any_element();
    };
    let next = shown_at(message + 1);
    let first = i == 0 || rows[i - 1].message != message;
    let last = rows.get(i + 1).is_none_or(|next| next.message != message);
    let row = SharedString::from(match piece {
        Piece::Whole => format!("row-{}", m.id),
        Piece::Head => format!("row-{}-head", m.id),
        Piece::Step { step, from, .. } => format!("row-{}-{step}-{from}", m.id),
        Piece::Foot => format!("row-{}-foot", m.id),
    });
    // Whatever the chat's first message draws as keeps the gap above it.
    let top = first && message == 0;
    if m.role == MessageRole::User && patchwork_design_theme::chat::turns::is_goal_upkeep(&m.text) {
        // The goal above the composer already shows what the command did, and a continuation
        // only carries the goal on.
        return div()
            .id(row)
            .when(top, |d| d.pt(px(TOP_GAP)))
            .into_any_element();
    }
    if m.role == MessageRole::User && upkeep(&m.text) == Some(Upkeep::Compact) {
        let was = before
            .get(message)
            .copied()
            .flatten()
            .filter(|_| AppState::get(cx).settings.tokens.show_usage);
        return compacted_divider(row, compaction_state(next, busy), was, top, t)
            .into_any_element();
    }
    // The divider above a /compact already says how it went, so its reply shows nothing more
    // unless it said or did something besides compacting.
    let only_compacts = m.text.trim().is_empty()
        && m.parts.iter().all(|p| matches!(p, Part::Compaction { .. }))
        && matches!(m.status, MessageStatus::Streaming | MessageStatus::Complete);
    if m.role == MessageRole::Assistant
        && only_compacts
        && previous.is_some_and(|p| {
            p.role == MessageRole::User && upkeep(&p.text) == Some(Upkeep::Compact)
        })
    {
        return div().id(row).into_any_element();
    }
    let entered = arrival_is_recent(
        &w.transcript.entered_messages,
        &m.id,
        m.role,
        Instant::now(),
    );
    let body = if m.role == MessageRole::User {
        let el = user_message::user_message(w, m, t, cx).into_any_element();
        if entered {
            div()
                .relative()
                .child(el)
                .with_animation(
                    SharedString::from(format!("msg-in-{}", m.id)),
                    Animation::new(BUBBLE_ENTER).with_easing(ease_out_quint()),
                    |el, d| el.opacity(d).top(px(BUBBLE_RISE * (1. - d))),
                )
                .into_any_element()
        } else {
            el
        }
    } else {
        let el = reply_piece(w, chat, m, previous, piece, t, cx).into_any_element();
        if entered {
            div()
                .relative()
                .child(el)
                .with_animation(
                    SharedString::from(format!("piece-in-{row}")),
                    Animation::new(PIECE_ENTER).with_easing(ease_out_quint()),
                    |el, d| el.opacity(d).top(px(PIECE_RISE * (1. - d))),
                )
                .into_any_element()
        } else {
            el
        }
    };
    // A reply's first piece stands for the whole reply.
    let label = match (m.role == MessageRole::User, first) {
        (true, _) => Some("Your message"),
        (false, true) => Some("Reply"),
        (false, false) => None,
    };
    div()
        .id(row)
        .when_some(label, |d, label| d.role(Role::Article).aria_label(label))
        .px_6()
        .child(
            div()
                .flex()
                .flex_col()
                .when(last, gpui::Styled::pb_5)
                .when(top, |d| d.pt(px(TOP_GAP)))
                .when(m.role != MessageRole::User, |d| d.max_w(px(REPLY_MAX_W)))
                .child(body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::{arrival_is_recent, compaction_state, track_transcript_arrivals};
    use patchwork_client::local::core::chats::{Message, Role};
    use patchwork_design_theme::chat::turn_contents::Compaction;

    fn reply(status: &str, parts: &str) -> Message {
        serde_json::from_str(&format!(
            r#"{{"id":"r","role":"assistant","text":"","createdAt":0,"status":"{status}","parts":{parts}}}"#
        ))
        .expect("a reply")
    }

    const COMPACTED: &str = r#"[{"type":"compaction","done":true}]"#;
    const WENT_ON: &str = r#"[{"type":"compaction","done":true},{"type":"text","text":"on"}]"#;

    #[test]
    fn no_reply_compacts_while_busy_and_stops_after() {
        assert_eq!(compaction_state(None, true), Compaction::Compacting);
        assert_eq!(compaction_state(None, false), Compaction::Stopped);
    }

    #[test]
    fn a_streaming_reply_is_compacting_until_it_goes_on() {
        assert_eq!(
            compaction_state(Some(&reply("streaming", COMPACTED)), false),
            Compaction::Compacting
        );
        assert_eq!(
            compaction_state(Some(&reply("streaming", WENT_ON)), false),
            Compaction::Compacted
        );
    }

    #[test]
    fn a_stopped_reply_is_stopped_and_a_finished_one_compacted() {
        for status in ["error", "cancelled", "interrupted"] {
            assert_eq!(
                compaction_state(Some(&reply(status, COMPACTED)), false),
                Compaction::Stopped,
                "{status}"
            );
        }
        assert_eq!(
            compaction_state(Some(&reply("complete", COMPACTED)), false),
            Compaction::Compacted
        );
    }

    fn msg(id: &str, role: &str, queued: bool) -> Arc<Message> {
        Arc::new(
            serde_json::from_str(&format!(
                r#"{{"id":"{id}","role":"{role}","text":"hi","createdAt":0,"status":"complete","queued":{queued},"parts":[]}}"#
            ))
            .expect("a message"),
        )
    }

    #[test]
    fn transcript_arrivals_skip_loaded_history_and_animate_live_additions() {
        let mut seen = HashSet::new();
        let mut entered = HashMap::new();
        let mut primed = false;
        let now = Instant::now();

        let m1 = msg("m1", "user", false);
        let m2 = msg("m2", "assistant", false);
        let m3_queued = msg("m3", "user", true);
        track_transcript_arrivals(
            &mut seen,
            &mut entered,
            &mut primed,
            &[Arc::clone(&m1), Arc::clone(&m2), Arc::clone(&m3_queued)],
            false,
            false,
            now,
        );
        assert!(primed);
        assert!(entered.is_empty());
        assert!(seen.contains("m1"));
        assert!(!seen.contains("m3"));

        let m3_sent = msg("m3", "user", false);
        let m4 = msg("m4", "assistant", false);
        track_transcript_arrivals(
            &mut seen,
            &mut entered,
            &mut primed,
            &[Arc::clone(&m1), m2, m3_sent, m4],
            true,
            false,
            now,
        );
        assert!(!entered.contains_key("m1"));
        assert!(entered.contains_key("m3"));
        assert!(entered.contains_key("m4"));
        assert!(arrival_is_recent(&entered, "m3", Role::User, now));
        assert!(!arrival_is_recent(
            &entered,
            "m3",
            Role::User,
            now + Duration::from_secs(1)
        ));
        assert!(!arrival_is_recent(
            &entered,
            "m4",
            Role::Assistant,
            now + Duration::from_secs(1)
        ));

        track_transcript_arrivals(
            &mut seen,
            &mut entered,
            &mut primed,
            &[Arc::clone(&m1)],
            true,
            false,
            now + Duration::from_secs(1),
        );
        assert!(entered.is_empty());

        track_transcript_arrivals(
            &mut seen,
            &mut entered,
            &mut primed,
            &[m1],
            false,
            true,
            now,
        );
        assert!(primed);
        assert!(entered.contains_key("m1"));
    }
}

#[cfg(test)]
mod copy_item_tests {
    use gpui::base::{Root, TextSelection};
    use gpui::{
        Modifiers, MouseButton, MouseUpEvent, TestAppContext, VisualTestContext, div, point,
        prelude::*, px, rems,
    };
    use patchwork_design_theme::text::markdown::markdown;
    use patchwork_design_theme::text::selection::{select_all, whole_chat};
    use patchwork_design_theme::Theme;

    use super::copy_item;

    /// A chat's text, and below it a row with a menu item's side padding holding the Copy item.
    struct Menu;

    impl Render for Menu {
        fn render(&mut self, _: &mut gpui::Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(markdown("Some text.", "copy-item-test"))
                .child(whole_chat())
                .child(
                    div()
                        .absolute()
                        .top(px(100.))
                        .left_0()
                        .w(px(200.))
                        .h(px(26.))
                        .flex()
                        .px(rems(0.5))
                        .child(copy_item()),
                )
        }
    }

    fn press(cx: &mut VisualTestContext, x: f32, y: f32) {
        let at = point(px(x), px(y));
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_event(MouseUpEvent {
            position: at,
            button: MouseButton::Left,
            modifiers: Modifiers::none(),
            click_count: 1,
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn a_press_anywhere_on_the_copy_row_keeps_the_selection(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui::init(cx);
            cx.set_global(gpui::component::Theme::default());
            cx.set_global(Theme::dark());
        });
        let window = cx.add_window(|window, cx| Root::new(cx.new(|_| Menu), window, cx));
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.run_until_parked();
        cx.update(|window, cx| select_all("Some text.".to_owned(), window, cx));
        cx.run_until_parked();
        // In the row's side padding, at either edge, and on its label.
        for x in [2., 198., 40.] {
            press(cx, x, 113.);
            assert!(
                cx.update(TextSelection::has_selection),
                "a press at {x} dropped it"
            );
        }
        // A press off the row drops it, as anywhere else in the window.
        press(cx, 300., 300.);
        assert!(!cx.update(TextSelection::has_selection));
    }
}
