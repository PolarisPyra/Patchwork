//! A reply cut into the pieces the chat lists, and the piece that says a goal was cleared.

use std::collections::HashMap;
use std::ops::Range;

use crate::window::Workspace;
use super::frame::foot;
use super::steps::{reply_step, work_group_key};
use super::frame::head;
use gpui::{Div, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{Message, Chat};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_md, fs_xs, radius_sm, Theme};
use quilt::Sizable as _;
use quilt::button::{Button, ButtonVariants as _};
use patchwork_ui::icons::icon;
use patchwork_ui::text::markdown;
use patchwork_ui::chat::{
    turn_contents::Step, turn_contents::fold_layout_of, turn_contents::is_goal_cleared_reply,
    turn_contents::StepPlan, turn_contents::shown, turn_contents::steps_of,
};
use crate::chat::transcript::message_list::Piece;

/// `ACTION_CLASS`: a reply's small text buttons.
pub(super) fn action_button(id: String, label: &'static str, name: IconName, t: &Theme) -> Button {
    patchwork_ui::button(SharedString::from(id))
        .ghost()
        .small()
        .accessibility_label(label)
        .h_6()
        .px_1p5()
        .rounded(px(radius_sm()))
        .text_color(t.text_muted)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .text_size(px(fs_xs()))
                .child(icon(name, 13.))
                .child(label),
        )
}

/// Most calls of a group one piece holds, so a long run of calls is laid out a few at a time as
/// it scrolls into view.
pub(super) const CALLS_PER_PIECE: usize = 10;

/// About how much of a long text a piece draws, in bytes.
pub(crate) const TEXT_PER_PIECE: usize = 600;

/// A reply cut into pieces, with what the next cut of the same reply starts from.
#[derive(Debug)]
pub struct Cut {
    pub pieces: Vec<Piece>,
    pub plan: StepPlan,
    pub texts: TextCuts,
}

/// Cached cut boundaries for one streaming text part.
#[derive(Debug, Default)]
pub struct TextCut {
    len: usize,
    /// Up to 32 bytes immediately preceding the tail cut, guarding the incremental fast path
    /// against non-append edits.
    prefix_tail: [u8; 32],
    prefix_tail_len: u8,
    parts: Vec<Range<usize>>,
}

/// Where each of a streaming reply's texts was cut, by the part it is and its cached boundaries.
pub type TextCuts = HashMap<usize, TextCut>;

/// The pieces a reply is drawn in, one item of the transcript's list each, in the order they show.
///
/// Its head line comes first, then each step it shows (a long group of calls a few calls at a
/// time, a long text a few blocks at a time), then its files, notices and actions. `plan` and
/// `texts` are from its last cut while it streams, and spare reading again what did not change.
#[must_use]
pub fn pieces_of(
    w: &crate::chat::ChatUi,
    notes: patchwork_ui::chat::turn_contents::StepView,
    compact: bool,
    m: &Message,
    plan: Option<StepPlan>,
    mut texts: TextCuts,
) -> Cut {
    let plan = StepPlan::after(plan, m, notes);
    let streaming = m.is_streaming();
    // A streaming reply folds none of its steps, and each of its long groups grows a call at a
    // time, so its steps are not all read again for each.
    let settled = if streaming {
        Vec::new()
    } else {
        plan.steps(m).unwrap_or_default()
    };
    let clears =
        |i| plan.group(m, i).is_none() && plan.step(m, i).is_some_and(|step| clears_goal(&[step]));
    if plan.count() > 0 && (0..plan.count()).all(clears) {
        return Cut {
            pieces: vec![Piece::Whole],
            plan,
            texts,
        };
    }
    let layout = fold_layout_of(m, &settled, streaming);
    let open = is_open(w, m, compact);
    let mut pieces = Vec::new();
    if streaming || layout.folds {
        pieces.push(Piece::Head);
    }
    for i in 0..plan.count() {
        if layout.folds
            && !open
            && settled
                .get(i)
                .is_none_or(|step| !shown(m, step, i, layout.hidden))
        {
            continue;
        }
        if let Some((first, count)) = plan.group(m, i) {
            let key = work_group_key(m, std::slice::from_ref(&first));
            let each = if w.transcript.open_work.contains(&key) {
                CALLS_PER_PIECE
            } else {
                count
            };
            pieces.extend((0..count).step_by(each).map(|from| Piece::Step {
                step: i,
                from,
                to: (from + each).min(count),
            }));
            continue;
        }
        let Some(step) = plan.step(m, i) else {
            continue;
        };
        match step {
            // A message whose words have not arrived yet draws nothing.
            Step::Said("") => {}
            Step::Text(text) | Step::Said(text) => {
                if let Some(part) = plan.text_part(i).filter(|_| streaming) {
                    let cut = texts.entry(part).or_default();
                    if cut.len != text.len() || cut.parts.is_empty() {
                        let prefix_matches = cut
                            .parts
                            .last()
                            .filter(|_| cut.parts.len() >= 2 && text.len() > cut.len)
                            .is_some_and(|last| {
                                let n = usize::from(cut.prefix_tail_len);
                                n > 0
                                    && last.start >= n
                                    && last.start <= text.len()
                                    && text.as_bytes()[last.start - n..last.start]
                                        == cut.prefix_tail[..n]
                            });
                        if prefix_matches {
                            markdown::extend_parts(text, &mut cut.parts, TEXT_PER_PIECE);
                        } else {
                            cut.parts = markdown::parts_of(text, TEXT_PER_PIECE);
                        }
                        cut.len = text.len();
                        if let Some(last) = cut.parts.last().filter(|_| cut.parts.len() >= 2) {
                            let n = last.start.min(cut.prefix_tail.len());
                            cut.prefix_tail[..n]
                                .copy_from_slice(&text.as_bytes()[last.start - n..last.start]);
                            cut.prefix_tail_len = n as u8;
                        } else {
                            cut.prefix_tail_len = 0;
                        }
                    }
                    pieces.extend(cut.parts.iter().map(|part| Piece::Step {
                        step: i,
                        from: part.start,
                        to: part.end,
                    }));
                } else {
                    pieces.extend(markdown::parts_of(text, TEXT_PER_PIECE).into_iter().map(
                        |part| Piece::Step {
                            step: i,
                            from: part.start,
                            to: part.end,
                        },
                    ));
                }
            }
            _ => pieces.push(Piece::Step {
                step: i,
                from: 0,
                to: 0,
            }),
        }
    }
    pieces.push(Piece::Foot);
    Cut {
        pieces,
        plan,
        texts,
    }
}

/// A reply that only says the goal was cleared, which shows as one line.
pub(crate) fn clears_goal(steps: &[Step]) -> bool {
    !steps.is_empty()
        && steps
            .iter()
            .all(|s| matches!(s, Step::Text(text) if is_goal_cleared_reply(text)))
}

/// Whether the reply's steps are open: opened by hand, or seen streaming and not closed since.
#[must_use]
pub fn is_open(w: &crate::chat::ChatUi, m: &Message, compact: bool) -> bool {
    if compact {
        w.transcript.open_folds.contains(&m.id)
    } else {
        w.transcript.open_folds.contains(&m.id) != w.transcript.streamed.contains(&m.id)
    }
}

/// One piece of a reply.
pub fn reply_piece(
    w: &Workspace,
    chat: &Chat,
    m: &Message,
    previous: Option<&Message>,
    piece: Piece,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    match piece {
        Piece::Whole => goal_cleared(w, chat, m, previous, t, cx),
        Piece::Head => head(w, m, t, cx),
        Piece::Step { step, from, to } => reply_step(w, m, step, from..to, t, cx),
        Piece::Foot => {
            let foot = foot(w, chat, m, previous, true, t, cx);
            div()
                .flex()
                .flex_col()
                .gap_2p5()
                .when(!foot.is_empty(), gpui::Styled::pt_2p5)
                .children(foot)
        }
    }
}

/// A reply that only clears the goal: its line, then its files and notices.
pub(super) fn goal_cleared(
    w: &Workspace,
    chat: &Chat,
    m: &Message,
    previous: Option<&Message>,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let notes = w.step_view(cx);
    let text = crate::chat::transcript::message_list::plan_for(w, m, notes)
        .and_then(|plan| plan.steps(m))
        .unwrap_or_else(|| steps_of(m, notes))
        .iter()
        .filter_map(|s| match s {
            Step::Text(text) => Some(*text),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");
    div()
        .flex()
        .flex_col()
        .gap_2p5()
        .child(
            div()
                .min_h_6()
                .flex()
                .gap_1p5()
                .text_size(px(fs_md()))
                .text_color(t.text_muted)
                .child(
                    div()
                        // Drops the 14px check onto the first 20px line of text.
                        .pt(px(3.))
                        .child(icon(IconName::Check, 14.).text_color(t.text_subtle)),
                )
                .child(div().flex_1().min_w_0().child(text)),
        )
        .children(foot(w, chat, m, previous, false, t, cx))
}
