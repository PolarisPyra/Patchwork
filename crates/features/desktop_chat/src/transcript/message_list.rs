//! The transcript: the open chat's messages in a list that draws only what is in view.

// Rust guideline compliant 2026-11-28

use gpui::component::scroll::ScrollableElement as _;
use gpui::component::button::{Button, ButtonVariants as _};
use gpui::component::marker::{Marker, MarkerContent, MarkerVariant};
use gpui::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui::component::{ActiveTheme as _, IconName};
use crate::prelude::*;
use patchwork_client::AppState;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, Div, FollowMode, ListAlignment, ListState, Pixels, Role, SharedString, Window, div,
    list, prelude::*, px,
};
use patchwork_client::local::core::orchestration::{Upkeep, upkeep};
use patchwork_client::local::core::chats::{Message, MessageStatus, Part, Role as MessageRole, Chat};

use patchwork_design_theme::{fs_xs, Theme};
use patchwork_design_text::format_tokens;
use crate::window::{is_busy};

use crate::panes::PaneId;
use super::reply::{is_open, pieces_of, reply_piece};
use patchwork_views_chat::turn_contents::Compaction;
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
    /// A reply still streaming keeps none: it changes in place, and is cut again every frame.
    of: Option<Arc<Message>>,
    /// Whether the reply's steps were open.
    open: bool,
    cut: Vec<Piece>,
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
    let mut cut = std::mem::take(&mut w.transcript.pieces);
    if !same_chat {
        cut.clear();
    }
    let mut changed = false;
    let mut streaming = Vec::new();
    let mut shown = 0;
    for (i, m) in chat.messages.iter().filter(|m| !m.queued).enumerate() {
        shown = i + 1;
        let live = m.is_streaming();
        if live {
            streaming.push(i);
        }
        let open = m.role != MessageRole::User && is_open(w, m);
        let kept = cut
            .get(i)
            .is_some_and(|c| c.open == open && c.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, m)));
        if kept {
            continue;
        }
        let pieces = if m.role == MessageRole::User {
            vec![Piece::Whole]
        } else {
            pieces_of(w, notes, m)
        };
        changed |= cut.get(i).is_none_or(|c| c.id != m.id || c.cut != pieces);
        let next = Pieces {
            id: m.id.clone(),
            of: (!live).then(|| Arc::clone(m)),
            open,
            cut: pieces,
        };
        match cut.get_mut(i) {
            Some(c) => *c = next,
            None => cut.push(next),
        }
    }
    changed |= cut.len() != shown;
    cut.truncate(shown);
    let list = &w.transcript.list;
    if same_chat && !changed {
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
    if same_chat {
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
        list.reset(rows.len());
        list.set_follow_mode(FollowMode::Tail);
        w.transcript.rail.clear();
    }
    w.transcript.rows = (Some(chat.id.clone()), rows);
    w.transcript.pieces = cut;
}

/// How long the transcript's width holds before every row is measured again.
const WIDTH_SETTLE: Duration = Duration::from_millis(150);

/// While the transcript's width keeps changing, as when the window or the sidebar is dragged, it
/// is drawn from a list that lays out only the rows in reach.
///
/// A new width throws away every row's
/// height, and the list that measures them all would lay out every row on every frame. Once the
/// width holds, every row is measured again, once.
///
/// A list just handed over has no bounds until it is laid out, so what reads them, as the turn
/// rail does, is drawn again on the frame after.
pub fn follow_width<W: ChatWindow>(w: &mut W, window: &mut Window, cx: &mut Context<W>) {
    let width = w.transcript.list.viewport_bounds().size.width;
    // A list just handed over has not been laid out yet.
    if width == px(0.) {
        return;
    }
    let last = std::mem::replace(&mut w.transcript.width, width);
    if last == width || last == px(0.) {
        return;
    }
    if w.transcript_settle.is_none() {
        let in_reach = ListState::new(0, ListAlignment::Top, px(800.));
        w.transcript.list = handed_over(&w.transcript.list, in_reach);
        // This frame lays it out.
        cx.on_next_frame(window, |_, _, cx| cx.notify());
    }
    w.transcript_settle = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(WIDTH_SETTLE).await;
        let _ = this.update_in(cx, |w, window, cx| {
            w.transcript_settle = None;
            let all = ListState::new(0, ListAlignment::Top, px(800.)).measure_all();
            w.transcript.list = handed_over(&w.transcript.list, all);
            // The next frame lays it out.
            cx.on_next_frame(window, |_, window, cx| {
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            });
            cx.notify();
        });
    }));
}

/// `to`, holding `from`'s rows and scrolled where `from` is.
fn handed_over(from: &ListState, to: ListState) -> ListState {
    to.reset(from.item_count());
    to.set_follow_mode(FollowMode::Tail);
    if !from.is_following_tail() {
        to.scroll_to(from.logical_scroll_top());
    }
    to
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
        Compaction::Stopped => "Compaction stopped".to_string(),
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
        .text_color(t.text_subtle)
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
    let rows = list(
        w.transcript.list.clone(),
        cx.processor(move |w, i: usize, _, cx| match pane {
            None => transcript_row(w, i, &before, busy, &theme, cx),
            Some(pane) => w
                .in_pane(pane, |w| transcript_row(w, i, &before, busy, &theme, cx))
                .unwrap_or_else(|| gpui::Empty.into_any_element()),
        }),
    )
    .flex_1()
    .min_h_0();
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
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                // The rail's strips reach 44px in from the edge when they widen.
                .when(pane.is_none() && turn_rail::has_rail(w, &shown), |d| {
                    d.pr(px(28.))
                })
                .text_size(px(patchwork_design_theme::fs_md()))
                .child(rows)
                .context_menu(text_menu),
        )
        .vertical_scrollbar(&w.transcript.list)
        .children(
            pane.is_none()
                .then(|| jump_to_latest(&w.transcript.list, cx))
                .flatten(),
        )
        .children(rail)
}

/// The transcript's right-click menu: copy the selected text, or select the whole chat as
/// Ctrl+A does. The menu is built as it opens; Copy takes the text then, since the press on the
/// item drops the selection before the item runs.
fn text_menu(menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
    use patchwork_design_text::selection::{SelectAllText, copy_text, selected_text};
    let text = selected_text(window, cx);
    let empty = text.is_empty();
    menu.item(
        PopupMenuItem::new("Copy")
            .icon(IconName::Copy)
            .disabled(empty)
            .on_click(move |_, _, cx| copy_text(text.clone(), cx)),
    )
    .item(PopupMenuItem::new("Select all").action(Box::new(SelectAllText)))
}

/// Whether the transcript is scrolled up from its end: it can scroll, it does not follow new
/// output, and it is not at the bottom.
fn is_scrolled_up(max_offset_y: Pixels, following: bool, at_end: bool) -> bool {
    max_offset_y > px(0.) && !following && !at_end
}

/// gpui-kit's `MessageScroller` jump-to-latest button, over the transcript's own list: the turn
/// rail and the text selection read that list, and the kit's scroller keeps its list private.
/// Shown once the list is scrolled up from its end; a click follows the tail again.
fn jump_to_latest<W: ChatWindow>(list: &ListState, cx: &mut Context<W>) -> Option<AnyElement> {
    if !is_scrolled_up(
        list.max_offset_for_scrollbar().y,
        list.is_following_tail(),
        list.is_scrolled_to_end().unwrap_or(false),
    ) {
        return None;
    }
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
                Button::new("transcript-jump-to-latest")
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
                        let list = &w.transcript.list;
                        list.set_follow_mode(FollowMode::Tail);
                        list.scroll_to_end();
                        cx.notify();
                    })),
            )
            .into_any_element(),
    )
}

/// The gap above a chat's first message, which keeps it clear of the controls floating over the
/// transcript's top until it scrolls under them.
const TOP_GAP: f32 = 64.;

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
    let mut around = chat
        .messages
        .iter()
        .map(Arc::as_ref)
        .filter(|m| !m.queued)
        .skip(message.saturating_sub(1));
    let previous = if message > 0 { around.next() } else { None };
    let Some(m) = around.next() else {
        return gpui::Empty.into_any_element();
    };
    let next = around.next();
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
    if m.role == MessageRole::User && patchwork_views_chat::turns::is_goal_upkeep(&m.text) {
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
    let body = if m.role == MessageRole::User {
        user_message::user_message(w, m, t, cx).into_any_element()
    } else {
        reply_piece(w, chat, m, previous, piece, t, cx).into_any_element()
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
                .when(m.role != MessageRole::User, |d| d.max_w(px(820.)))
                .child(body),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{compaction_state, is_scrolled_up};
    use gpui::px;
    use patchwork_client::local::core::chats::Message;
    use patchwork_views_chat::turn_contents::Compaction;

    fn reply(status: &str, parts: &str) -> Message {
        serde_json::from_str(&format!(
            r#"{{"id":"r","role":"assistant","text":"","createdAt":0,"status":"{status}","parts":{parts}}}"#
        ))
        .expect("a reply")
    }

    const COMPACTED: &str = r#"[{"type":"compaction","done":true}]"#;
    const WENT_ON: &str = r#"[{"type":"compaction","done":true},{"type":"text","text":"on"}]"#;

    #[test]
    fn jump_shows_only_when_scrolled_up() {
        assert!(is_scrolled_up(px(120.), false, false));
        assert!(!is_scrolled_up(px(0.), false, false), "nothing to scroll");
        assert!(!is_scrolled_up(px(120.), true, false), "following the tail");
        assert!(!is_scrolled_up(px(120.), false, true), "at the end");
    }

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
}
