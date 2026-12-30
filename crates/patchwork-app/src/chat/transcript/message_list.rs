//! The transcript: the open chat's messages in a list that draws only what is in view.

use crate::window::Workspace;
use quilt::button::ButtonVariants as _;
use quilt::{Marker, MarkerAlignment, MarkerContent, MarkerVariant};
use quilt::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use patchwork_client::AppState;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt as _, AnyElement, Div, FollowMode, ListState, Role, SharedString,
    Window, div, ease_out_quint, prelude::*, px,
};
use patchwork_client::local::core::orchestration::{Upkeep, upkeep};
use patchwork_client::local::core::chats::{Message, MessageStatus, Part, Role as MessageRole, Chat};
use patchwork_domain::chats::ModelChange;

use patchwork_ui::{fs_xs, Theme};
use patchwork_ui::text::format_tokens;

use crate::chat::panes::PaneId;
use super::reply::{Cut, TextCuts, is_open, pieces_of, reply_piece};
use patchwork_ui::chat::turn_contents::{Compaction, StepPlan};
use super::view_state::{TranscriptView, is_scrolled_up};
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
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// Keep allocation identity for invalidation without retaining a closed chat’s message body.
    /// A reply still streaming keeps none: it changes in place, and is cut again once its plan
    /// no longer fits it.
    of: Option<Weak<Message>>,
    /// Whether the reply's steps were open.
    open: bool,
    toggles: u64,
    cut: Vec<Piece>,
    plan: Option<StepPlan>,
    texts: TextCuts,
    /// How long the reply's text and its last part were, which grow without its steps changing.
    written: (usize, usize),
}

/// How much of `m` has been written, as `Pieces::written` keeps it.
fn written(m: &Message) -> (usize, usize) {
    let last = match m.parts.last() {
        Some(Part::Text { text } | Part::Thinking { text, .. }) => text.len(),
        _ => 0,
    };
    (m.text.len(), last)
}

/// Where the steps of the shown message `m` are, while that still reads `m`.
pub(crate) fn plan_for<'a>(
    w: &'a crate::chat::ChatUi,
    m: &Message,
    notes: patchwork_ui::chat::turn_contents::StepView,
) -> Option<&'a StepPlan> {
    plan_in(&w.transcript, m, notes)
}

/// The step plan of `m` as `transcript` last cut it, while it still fits.
pub(crate) fn plan_in<'a>(
    transcript: &'a TranscriptView,
    m: &Message,
    view: patchwork_ui::chat::turn_contents::StepView,
) -> Option<&'a StepPlan> {
    transcript
        .pieces
        .iter()
        .rev()
        .find(|p| p.id == m.id)?
        .plan
        .as_ref()
        .filter(|plan| plan.fits(m, view))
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

/// Keeps the transcript's list in step with the open chat.
///
/// Another chat starts over at its end, items that arrive or go are spliced in, and the last item
/// and the last piece of any reply still streaming are measured again, since they can grow out of
/// sight. A reply that starts or stops being read aloud is measured again too, since it is drawn
/// differently while it is.
pub fn sync_transcript(w: &mut Workspace, cx: &mut gpui::App) {
    sync_rows(w, cx);
    #[cfg(feature = "voice")]
    {
        let spoken = w.composer.read(cx).spoken_message().map(str::to_owned);
        let before = std::mem::replace(&mut w.transcript.spoken, spoken.clone());
        if before != spoken {
            let changed = [before, spoken];
            let rows = &w.transcript.rows.1;
            for (i, _) in rows
                .iter()
                .enumerate()
                .filter(|(_, row)| changed.iter().flatten().any(|id| *id == row.id))
            {
                w.transcript.list.remeasure_items(i..i + 1);
            }
        }
    }
}

fn sync_rows(w: &mut Workspace, cx: &mut gpui::App) {
    let notes = w.step_view(cx);
    let compact = AppState::get(cx).settings.compact_tools;
    let w: &mut crate::chat::ChatUi = w;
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
    if !same_chat {
        // The last chat's pictures go with it; a chat taken back decodes the ones it shows again.
        w.transcript.images = gpui::RetainAllImageCache::new(cx);
    }
    let now = Instant::now();
    if !same_chat {
        w.transcript.seen_messages.clear();
        w.transcript.entered_messages.clear();
        w.transcript.primed = expect_new;
    }
    w.transcript
        .entered_messages
        .retain(|_, at| now.saturating_duration_since(*at) < BUBBLE_ENTER);
    let mut cut = std::mem::take(&mut w.transcript.pieces);
    if !same_chat && !resumed {
        cut.clear();
    }
    let mut changed = false;
    // The unchanged-row path always remeasures the final row. Only collect live
    // messages before it, so a single streaming tail needs no allocation or extra splice.
    let last_message = w.transcript.rows.1.last().map(|row| row.message);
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
        if live && last_message.is_some_and(|last| i < last) {
            streaming.push(i);
        }
        let open = m.role != MessageRole::User && is_open(w, m, compact);
        let kept = cut.get(i).is_some_and(|c| {
            c.open == open
                && c.toggles == w.transcript.work_toggles
                && match &c.of {
                    Some(of) => std::ptr::eq(of.as_ptr(), Arc::as_ptr(m)),
                    None => {
                        live && c.id == m.id
                            && c.written == written(m)
                            && c.plan
                                .as_ref()
                                .is_some_and(|p| p.fits(m, notes) && p.is_current(m))
                    }
                }
        });
        // A reused piece in this chat already went through arrival tracking. On resume
        // the pieces survive but the seen set starts over, so seed it even for reused rows.
        if (!same_chat || !kept) && !w.transcript.seen_messages.contains(&m.id) {
            w.transcript.seen_messages.insert(m.id.clone());
            if w.transcript.primed {
                w.transcript.entered_messages.insert(m.id.clone(), now);
            }
        }
        if kept {
            continue;
        }
        let (pieces, plan, texts) = if m.role == MessageRole::User {
            (vec![Piece::Whole], None, TextCuts::new())
        } else {
            let (plan, texts) = match cut.get_mut(i) {
                Some(c) if live && c.id == m.id && c.of.is_none() => {
                    (c.plan.take(), std::mem::take(&mut c.texts))
                }
                _ => (None, TextCuts::new()),
            };
            let Cut {
                pieces,
                plan,
                texts,
            } = pieces_of(w, notes, compact, m, plan, texts);
            (pieces, Some(plan), texts)
        };
        changed |= cut.get(i).is_none_or(|c| c.id != m.id || c.cut != pieces);
        let next = Pieces {
            id: m.id.clone(),
            of: (!live).then(|| Arc::downgrade(m)),
            open,
            toggles: w.transcript.work_toggles,
            cut: pieces,
            plan,
            texts,
            written: written(m),
        };
        match cut.get_mut(i) {
            Some(c) => *c = next,
            None => cut.push(next),
        }
    }
    w.transcript.primed |= shown != 0;
    changed |= cut.len() != shown;
    cut.truncate(shown);
    let list = w.transcript.list.clone();
    if resumed {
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
        let kept_last = old.len().checked_sub(1).filter(|&last| last < same);
        list.splice(same..old.len() - tail, rows.len() - same - tail);
        if let Some(last) = kept_last {
            list.remeasure_items(last..last + 1);
        }
    } else {
        // Only the rows in view are laid out, from the end, so a long chat opens in one frame.
        list.reset(rows.len());
        list.set_follow_mode(FollowMode::Tail);
        w.transcript.drawn.set(false);
        w.transcript.rail.clear();
    }
    w.transcript.rows = (Some(chat.id.clone()), rows);
    w.transcript.pieces = cut;
}

impl Workspace {
    /// The first item of the shown message at `message` in the transcript's list.
    pub(crate) fn item_of(&self, message: usize) -> usize {
        self.transcript
            .rows
            .1
            .iter()
            .position(|r| r.message == message)
            .unwrap_or(message)
    }

    /// The item that draws the text `key` of the shown message at `message`: the piece with
    /// that text, or the message's first piece when the text is folded away.
    pub(crate) fn item_of_text(&self, message: usize, key: &str) -> usize {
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
                        if text_key(&m.id, step, from) == key
                            || format!("{}-plan-{step}-body", m.id) == key)
            })
            .unwrap_or_else(|| self.item_of(message))
    }
}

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

/// The changes of model or thinking level in `changes`, each as a line across the transcript
/// saying what the chat moved from and to. None when there are none.
fn model_changes<'a>(
    changes: impl Iterator<Item = &'a ModelChange>,
    w: &Workspace,
    t: &Theme,
    cx: &gpui::App,
) -> Option<AnyElement> {
    let composer = w.composer.read(cx);
    let markers: Vec<Marker> = changes
        .map(|change| {
            let text = format!(
                "Changed from {} to {}",
                composer.choice_label(&change.from),
                composer.choice_label(&change.to)
            );
            Marker::new()
                .id(SharedString::from(format!("model-change-{}", change.at)))
                .role(Role::Status)
                .with_variant(MarkerVariant::Plain)
                .alignment(MarkerAlignment::Center)
                .text_size(px(fs_xs()))
                .text_color(t.text_muted)
                .content(MarkerContent::new().text(text))
        })
        .collect();
    (!markers.is_empty()).then(|| {
        div()
            .px_6()
            .pb_5()
            .flex()
            .flex_col()
            .gap_2()
            .children(markers)
            .into_any_element()
    })
}

/// Chat `chat`'s transcript. Drawn for `pane` out
/// of focus, its rows are drawn with that pane's chat standing in for the open one, and it has no
/// turn rail.
pub fn transcript(
    w: &Workspace,
    pane: Option<PaneId>,
    chat: &Chat,
    t: &Theme,
    window: &Window,
    cx: &mut Context<Workspace>,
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
    let busy = chat.is_replying();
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
    let drag_scroll = w.transcript.drag_scroll.layer(list.clone());
    // Each row is a section of the selection, so a selection across rows the list does not draw
    // keeps its order and its ends, and copies those rows' text from here.
    let sections = SharedString::from(format!("transcript-{pane:?}-{}", chat.id));
    let (this, chat_id) = (cx.entity().downgrade(), chat.id.clone());
    quilt_base::TextSelection::set_section_text(
        sections.clone(),
        move |i, cx| {
            this.upgrade()
                .map(|w| w.read(cx).row_text(&chat_id, i, cx))
                .unwrap_or_default()
        },
        window,
        cx,
    );
    let images = w.transcript.images.clone();
    let render = cx.processor(move |w, i: usize, window, cx| {
        let row = match pane {
            None => transcript_row(w, pane, i, &before, busy, &theme, window, cx),
            Some(pane) => w
                .in_pane(pane, |w| {
                    transcript_row(w, Some(pane), i, &before, busy, &theme, window, cx)
                })
                .unwrap_or_else(|| gpui::Empty.into_any_element()),
        };
        // Each row draws its pictures from this chat's cache, not the app's, which keeps them.
        gpui::image_cache(images.clone())
            .child(quilt_base::TextSelection::section(sections.clone(), i, row))
            .into_any_element()
    });
    // The rail's pill reaches 52px in from the edge, and the rows' own 24px of padding plus this
    // leaves a 16px gap before it. The room is beside the list, not in it.
    let room = if pane.is_none() && turn_rail::has_rail(w, &shown) {
        px(44.)
    } else {
        px(0.)
    };
    let view = cx.entity_id();
    // After the frame that follows its first, which lays the chat out again at its full size.
    if w.transcript.drawn.get() && !w.transcript.rows.1.is_empty() {
        crate::prewarm_fonts_after(window);
    }
    if !w.transcript.drawn.get() {
        let drawn = Rc::clone(&w.transcript.drawn);
        window.on_next_frame(move |_, cx| {
            drawn.set(true);
            cx.notify(view);
        });
    }
    let rows = quilt::ScrollWheel::new(
        if pane.is_none() {
            "transcript-rows"
        } else {
            "pane-transcript-rows"
        },
        &list,
        gpui::list(list.clone(), render).size_full().min_h_0(),
    );
    // ScrollWheel notifies the view containing the list, which also draws the jump
    // button. Notifying the workspace here would invalidate all the other panels.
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
                .text_size(px(patchwork_ui::fs_md()))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .pr(room)
                        .child(rows)
                        .child(drag_scroll)
                        // The whole chat, which Ctrl+A selects.
                        .child(patchwork_ui::text::selection::whole_chat()),
                )
                // A thin bar at the edge, read from every row's measured height. It shows only
                // while the user scrolls, not while the chat follows a reply coming in.
                .child(
                    quilt::Scrollbar::new(&list)
                        .id("transcript-scrollbar")
                        .user_scroll_only(),
                )
                .context_menu({
                    let composer = pane.is_none().then(|| w.composer.clone());
                    move |menu, window, cx| text_menu(menu, composer.clone(), window, cx)
                }),
        )
        .children(jump)
        .children(rail)
}

/// The button that returns to the newest message, shown while the transcript is scrolled up.
fn jump_to_latest(
    list: &ListState,
    jump_anim: &std::cell::Cell<(bool, u64)>,
    cx: &mut Context<Workspace>,
) -> Option<AnyElement> {
    let (was_up, seq) = jump_anim.get();
    if !is_scrolled_up(list) {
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
    let reduced = cx.reduce_motion();
    let button = patchwork_ui::button("transcript-jump-to-latest")
        .secondary()
        .icon(patchwork_ui::icons::IconName::ArrowDown)
        .accessibility_label("Jump to latest")
        // A pill, unless corners are set square.
        .rounded(if patchwork_ui::radius() == 0. {
            px(0.)
        } else {
            px(9999.)
        })
        .border_1()
        .border_color(patchwork_ui::theme(cx).border)
        .bg(patchwork_ui::theme(cx).bg_app)
        .text_color(patchwork_ui::theme(cx).text)
        .on_click(cx.listener(|w, _, _, cx| {
            w.transcript.list.set_follow_mode(FollowMode::Tail);
            cx.notify();
        }));
    let content = if reduced {
        button.into_any_element()
    } else {
        div()
            .relative()
            .child(button)
            .child(quilt::ShimmerCover::new("jump-cover"))
            .with_animation(
                ("transcript-jump-in", seq),
                Animation::new(JUMP_ENTER).with_easing(ease_out_quint()),
                |el, d| el.opacity(d).top(px(8. * (1. - d))),
            )
            .into_any_element()
    };
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_4()
            .flex()
            .justify_center()
            .child(content)
            .into_any_element(),
    )
}

/// The transcript's right-click menu: copy the selected text, or select the whole chat as
/// Ctrl+A does.
fn text_menu(
    menu: PopupMenu,
    composer: Option<gpui::Entity<crate::chat::composer::Composer>>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    use quilt_base::TextSelection;
    use patchwork_ui::text::selection::SelectAllText;
    let empty = !TextSelection::has_selection(window, cx);
    let menu = menu.item(
        PopupMenuItem::element(|_, _| {
            kept_item("transcript-menu-copy", "Copy", Some("icons/copy.svg"))
        })
        .disabled(empty)
        // What quilt-base's root copies on Ctrl+C.
        .on_click(|_, window, cx| {
            let text = TextSelection::selected_text(window, cx).trim().to_owned();
            if !text.is_empty() {
                patchwork_clipboard::write_text(text, cx);
            }
        }),
    );
    let menu = match composer {
        Some(composer) => menu.item(
            PopupMenuItem::element(|_, _| {
                kept_item("transcript-menu-quote", "Quote in reply", None)
            })
            .disabled(empty)
            .on_click(move |_, window, cx| {
                let text = TextSelection::selected_text(window, cx).trim().to_owned();
                if !text.is_empty() {
                    composer.update(cx, |c, cx| c.quote(&text, window, cx));
                }
            }),
        ),
        None => menu,
    };
    menu.item(PopupMenuItem::new("Select all").action(Box::new(SelectAllText)))
}

/// The menu's Copy row. A press anywhere else in the window drops the selection before the click
/// runs, so the row keeps it, as quilt-base's guide has a control that acts on the selection do.
/// It reaches over the row's side padding, so a press anywhere on the row keeps it.
fn kept_item(
    id: &'static str,
    label: &'static str,
    icon: Option<&'static str>,
) -> impl IntoElement {
    use quilt_base::ElementExt as _;
    use quilt::Sizable as _;
    div()
        .flex()
        .flex_1()
        .self_stretch()
        .items_center()
        .gap_x_1()
        .mx(gpui::rems(-0.5))
        .px(gpui::rems(0.5))
        .keep_text_selection(id)
        .children(icon.map(|icon| quilt::Icon::new(icon, None).xsmall()))
        .child(label)
}

/// The gap above a chat's first message, which keeps it clear of the controls floating over the
/// transcript's top until it scrolls under them.
const TOP_GAP: f32 = 64.;

/// The widest an agent's reply runs, from the chat's start edge.
pub(crate) const REPLY_MAX_W: f32 = 820.;

/// Row `i` of the open chat's transcript, drawn once the list scrolls it into reach.
#[expect(
    clippy::too_many_arguments,
    reason = "row renderer forwards pane, compaction state, theme, window, and context"
)]
fn transcript_row(
    w: &Workspace,
    pane: Option<PaneId>,
    i: usize,
    before: &[Option<u64>],
    busy: bool,
    t: &Theme,
    window: &mut Window,
    cx: &mut Context<Workspace>,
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
    let changed = |after: u64, until: u64| {
        chat.model_changes
            .iter()
            .filter(move |c| c.at > after && c.at <= until)
    };
    let above = first
        .then(|| {
            let after = previous.map_or(0, |p| p.created_at);
            model_changes(changed(after, m.created_at), w, t, cx)
        })
        .flatten();
    let below = (last && next.is_none())
        .then(|| model_changes(changed(m.created_at, u64::MAX), w, t, cx))
        .flatten();
    if m.role == MessageRole::User && patchwork_ui::chat::turns::is_goal_upkeep(&m.text) {
        // The goal above the composer already shows what the command did, and a continuation
        // only carries the goal on.
        return div()
            .id(row)
            .when(top, |d| d.pt(px(TOP_GAP)))
            .children(above)
            .children(below)
            .into_any_element();
    }
    if m.role == MessageRole::User && upkeep(&m.text) == Some(Upkeep::Compact) {
        let was = before
            .get(message)
            .copied()
            .flatten()
            .filter(|_| AppState::get(cx).settings.tokens.show_usage);
        return div()
            .children(above)
            .child(compacted_divider(
                row,
                compaction_state(next, busy),
                was,
                top,
                t,
            ))
            .children(below)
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
        return div()
            .id(row)
            .children(above)
            .children(below)
            .into_any_element();
    }
    let entered = !cx.reduce_motion()
        && arrival_is_recent(
            &w.transcript.entered_messages,
            &m.id,
            m.role,
            Instant::now(),
        );
    let body = if m.role == MessageRole::User {
        let el = user_message::user_message(w, m, t, window, cx).into_any_element();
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
        if piece == Piece::Foot && !m.files.is_empty() {
            let git = patchwork_client::GitModel::read(cx);
            if !git.reply_files_scroll_queued && git.reply_needs_scroll_load(&m.id, &m.files) {
                patchwork_client::GitModel::entity(cx).update(cx, |git, _| {
                    git.reply_files_scroll_queued = true;
                });
                let this = cx.weak_entity();
                cx.defer(move |cx| {
                    patchwork_client::GitModel::entity(cx).update(cx, |git, _| {
                        git.reply_files_scroll_queued = false;
                    });
                    let _ = this.update(cx, |w, cx| match pane {
                        None => w.load_reply_files(cx),
                        Some(pane) => {
                            let folder = w.pane_folder(pane);
                            w.in_pane(pane, |w| w.load_reply_files_in(folder, cx));
                        }
                    });
                });
            }
        }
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
        .children(above)
        .child(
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
                ),
        )
        .children(below)
        .into_any_element()
}
