//! The chat's messages: the person's in bubbles at the right, the agent's as formatted text with
//! its tool runs folded, its approvals and errors, and markers where the context was compacted.

mod text;
mod blocks;
mod approval;
mod body;

use crate::shared::prefs::MobilePrefs;
use std::ops::{Range};
use gpui::{App};
use loom_core::{Element};
use patchwork_client::{PendingApproval, Session};
use patchwork_ui::{fs_sm, theme};
use crate::shared::TOUCH;
use crate::shared::time::{now_ms};
use super::{AWAY, NEAR_TOP, PAGE, State, WINDOW};
use crate::shell::{Shell};
use crate::ui::{Ui as _, col, scroll, text};

use body::{message_row};
pub(super) use text::single_line;
pub(super) use text::tool_label;
pub(super) use text::is_compacting_now;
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

pub(super) fn visible_range(state: &State, len: usize) -> Range<usize> {
    state
        .from
        .filter(|&ix| ix < len)
        .map_or_else(|| shown(len, state.older), |ix| ix..len)
}

/// The messages, scrolled to the newest, or from the turn picked in the turns sheet.
///
/// At most a few pages are built, so a long chat keeps few views; scrolling near the top loads
/// the page before and near the bottom the page after, dropping one at the other end.
pub(super) fn list(shell: &Shell, cx: &App) -> Element {
    let t = theme(cx);
    let state = &shell.screens.chat;
    let store = &Session::get(cx).messages;
    let messages = &store.list;
    let has_more_remote = store.has_more;
    let loading_older = store.loading_older;
    let messages_len = messages.len();
    let from = state.from.filter(|&ix| ix < messages.len());
    let now = now_ms();
    let mut rows = col()
        .prop("animate_rows", !MobilePrefs::get(cx).motion_reduced())
        .pad_h(16.0)
        .pad_top(8.0)
        .pad_bottom(16.0)
        .gap(16.0 * MobilePrefs::get(cx).density.scale());
    if from.is_some_and(|ix| ix > 0) {
        rows = rows.with_child(
            text("Show all messages")
                .with_key("all")
                .size(fs_sm())
                .fg(t.accent_text)
                .prop("text_align", "center")
                .fill_w()
                .pad_v(8.0)
                .min_h(TOUCH)
                .press(t.bg_hover)
                .label("Show all messages")
                .tap(|shell, cx| {
                    shell.screens.chat.show_newest();
                    super::load_visible_images(shell, cx);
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
    if from.is_none() && !more && has_more_remote {
        if loading_older {
            rows = rows.with_child(
                text("Loading earlier messages...")
                    .with_key("older-loading")
                    .size(fs_sm())
                    .fg(t.text_muted)
                    .prop("text_align", "center")
                    .fill_w()
                    .pad_v(8.0)
                    .min_h(TOUCH),
            );
        } else if let Some(chat_id) = state.chat.clone() {
            rows = rows.with_child(
                text("Load earlier messages")
                    .with_key("older-load")
                    .size(fs_sm())
                    .fg(t.accent_text)
                    .prop("text_align", "center")
                    .fill_w()
                    .pad_v(8.0)
                    .min_h(TOUCH)
                    .press(t.bg_hover)
                    .label("Load earlier messages")
                    .tap(move |shell, cx| {
                        let max_older = messages_len / PAGE + 1;
                        shell.screens.chat.older = (shell.screens.chat.older + 1).min(max_older);
                        Session::load_older_messages(chat_id.clone(), cx);
                        shell.refresh();
                    }),
            );
        }
    }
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
                approval::panel(
                    crate::screens::approvals::secret_notice(&waiting.title, cx),
                    cx,
                )
            } else if !waiting.questions.is_empty() {
                approval::panel(
                    crate::screens::approvals::questionnaire(shell, &waiting, true, cx),
                    cx,
                )
            } else {
                approval::pending_card(
                    shell,
                    "Subagent waiting for approval",
                    &waiting.title,
                    &waiting.detail,
                    &format!("sub-approval:{}", waiting.id),
                    Some(crate::screens::approvals::answers(waiting.clone(), cx)),
                    cx,
                )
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
        .on_scroll(move |shell, from_top, from_bottom, cx| {
            let away = newer || from_bottom > AWAY;
            let state = &mut shell.screens.chat;
            let mut load = false;
            if more && from_top <= NEAR_TOP {
                state.older += 1;
                load = true;
            } else if from.is_none() && has_more_remote && !loading_older && from_top <= NEAR_TOP {
                if let Some(chat_id) = state.chat.clone() {
                    let max_older = messages_len / PAGE + 1;
                    state.older = (state.older + 1).min(max_older);
                    Session::load_older_messages(chat_id, cx);
                    load = true;
                }
            } else if newer && from_bottom <= NEAR_TOP {
                state.older = state.older.saturating_sub(1);
                load = true;
            }
            if state.away != away || load {
                state.away = away;
                if load {
                    super::load_visible_images(shell, cx);
                }
                shell.refresh();
            }
        })
        .with_child(rows)
}
