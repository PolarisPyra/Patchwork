//! The chat's messages: the person's in bubbles at the right, the agent's as formatted text with
//! its tool runs folded, its approvals and errors, and markers where the context was compacted.

mod text;
mod blocks;
mod approval;
mod body;

use std::ops::{Range};
use gpui::{App};
use loom_core::{Element};
use patchwork_client::{PendingApproval, Session};
use patchwork_ui::{fs_lg, fs_sm, fs_xs, radius_lg, theme};
use crate::shared::time::{now_ms};
use super::{AWAY, NEAR_TOP, PAGE, WINDOW};
use crate::shell::{Shell};
use crate::ui::{markdown, Ui as _, col, scroll, text};

use body::{message_row};
pub(super) use text::single_line;
pub(super) use text::tool_label;
pub(super) use text::is_image_name;

/// The most of a tool's output shown.
const TOOL_OUTPUT_MAX: usize = 4000;
/// The most lines of a tool's output shown.
const TOOL_OUTPUT_LINES: i64 = 16;
/// Room kept at the left of the person's bubble, in dp.
const BUBBLE_INSET: f32 = 48.0;

/// The first of `len` messages shown when they start `older` pages above the newest page.
fn first_shown(len: usize, older: usize) -> usize {
    len.saturating_sub(PAGE.saturating_mul(older.saturating_add(1)))
}

/// The messages shown when they start `older` pages above the newest page, at most
/// [`WINDOW`] pages of them.
fn shown(len: usize, older: usize) -> Range<usize> {
    let start = first_shown(len, older);
    start..len.min(start.saturating_add(PAGE.saturating_mul(WINDOW)))
}

/// The messages, scrolled to the newest, or from the turn picked in the turns sheet.
///
/// At most a few pages are built, so a long chat keeps few views; scrolling near the top loads
/// the page before and near the bottom the page after, dropping one at the other end.
pub(super) fn list(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chat;
    let messages = &Session::get(cx).messages.list;
    let from = state.from.filter(|&ix| ix < messages.len());
    let now = now_ms();
    let mut rows = col()
        .prop("animate_rows", true)
        .pad_h(16.0)
        .pad_top(8.0)
        .pad_bottom(16.0)
        .gap(16.0);
    if from.is_some_and(|ix| ix > 0) {
        rows = rows.with_child(
            text("Show all messages")
                .with_key("all")
                .size(fs_sm())
                .fg(t.accent_text)
                .prop("text_align", "center")
                .fill_w()
                .pad_v(8.0)
                .tap(|shell, _| {
                    shell.screens.chat.show_newest();
                    shell.refresh();
                }),
        );
    }
    let range = from.map_or_else(
        || shown(messages.len(), state.older),
        |ix| ix..messages.len(),
    );
    let more = from.is_none() && range.start > 0;
    let newer = range.end < messages.len();
    for ix in range {
        if let Some(row) = message_row(shell, messages, ix, now, cx) {
            rows = rows.with_child(row);
        }
    }
    if let Some(open_chat) = state.chat.as_deref() {
        let child_approvals: Vec<PendingApproval> = Session::get(cx)
            .approvals
            .list
            .iter()
            .filter(|a| a.chat_id != open_chat && a.parent_chat_id.as_deref() == Some(open_chat))
            .cloned()
            .collect();
        for waiting in child_approvals {
            let card = if waiting.secret {
                col()
                    .bg(t.bg_panel)
                    .radius(radius_lg())
                    .pad(12.0)
                    .with_child(crate::screens::approvals::secret_notice(&waiting.title, cx))
            } else if !waiting.questions.is_empty() {
                col()
                    .bg(t.bg_panel)
                    .radius(radius_lg())
                    .pad(12.0)
                    .with_child(crate::screens::approvals::questionnaire(
                        shell, &waiting, true, cx,
                    ))
            } else {
                let mut card = col()
                    .bg(t.bg_panel)
                    .radius(radius_lg())
                    .pad(12.0)
                    .gap(8.0)
                    .with_child(
                        text("Subagent waiting for approval")
                            .size(fs_sm())
                            .bold()
                            .fg(t.warning),
                    )
                    .with_child(markdown::inline(
                        &waiting.title,
                        fs_lg(),
                        t.text,
                        false,
                        true,
                        cx,
                    ));
                if !waiting.detail.trim().is_empty() {
                    card = card.with_child(
                        text(waiting.detail.trim().to_string())
                            .prop("font_family", "mono")
                            .prop("selectable", true)
                            .size(fs_xs())
                            .fg(t.text_muted)
                            .lines(8),
                    );
                }
                card.with_child(crate::screens::approvals::answers(waiting.clone(), cx))
            };
            rows = rows.with_child(card.with_key(format!("sub-approval:{}", waiting.id)));
        }
    }
    let key = format!(
        "messages:{}:{}",
        state.chat.as_deref().unwrap_or("draft"),
        from.map_or_else(String::new, |ix| ix.to_string())
    );
    scroll()
        .with_key(key)
        .fill_w()
        .fill_h()
        .prop("stick_bottom", from.is_none() && !newer)
        .prop(
            "scroll_end",
            i64::try_from(state.scroll_end).unwrap_or(i64::MAX),
        )
        .on_scroll(move |shell, from_top, from_bottom, _| {
            let away = newer || from_bottom > AWAY;
            let state = &mut shell.screens.chat;
            let load = if more && from_top <= NEAR_TOP {
                state.older += 1;
                true
            } else if newer && from_bottom <= NEAR_TOP {
                state.older = state.older.saturating_sub(1);
                true
            } else {
                false
            };
            if state.away != away || load {
                state.away = away;
                shell.refresh();
            }
        })
        .with_child(rows)
}
