//! The pieces the chat and project lists share: a chat's row and the search field.

// Rust guideline compliant 2026-10-09

use std::collections::HashMap;

use gpui::App;
use loom_core::Element;
use patchwork_client::PendingApproval;
use patchwork_design_theme::{Theme, fs_md, fs_sm, fs_xs, theme};
use patchwork_mobile::shared::actions::title_of;
use patchwork_mobile::shared::time::ago_ms;
use patchwork_mobile::shared::{MARK, TOUCH, model_name};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, color, icon, input, row, text};

/// How many approvals wait in each chat, by chat id.
#[must_use]
pub(crate) fn approval_counts(approvals: &[PendingApproval]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for approval in approvals {
        *counts.entry(approval.chat_id.clone()).or_insert(0) += 1;
    }
    counts
}

/// The words under a chat's title while approvals wait in it.
#[must_use]
pub(crate) fn waiting_words(count: usize) -> String {
    if count == 1 {
        "Needs approval".to_string()
    } else {
        format!("{count} approvals waiting")
    }
}

/// The bell and the number of approvals waiting, in the warning color.
#[must_use]
pub(crate) fn approval_badge(count: usize, t: &Theme) -> Element {
    row()
        .gap(4.0)
        .with_child(icon("bell", 12.0, t.warning))
        .with_child(text(count.to_string()).size(fs_xs()).bold().fg(t.warning))
}

/// The dot that marks an agent running a turn.
#[must_use]
pub(crate) fn live_dot(t: &Theme) -> Element {
    col().w(8.0).h(8.0).radius(4.0).bg(t.accent_text)
}

/// A list row's mark: `glyph` in a round tile.
#[must_use]
pub(crate) fn mark(glyph: &str, t: &Theme) -> Element {
    row()
        .w(MARK)
        .h(MARK)
        .radius(MARK / 2.0)
        .justify("center")
        .bg(t.bg_hover)
        .with_child(icon(glyph, (MARK * 0.5).round(), t.text_muted))
}

/// One row of a list: the mark, the title with the time at its right and a live dot before the
/// time when running, and a quiet line under them.
#[must_use]
pub(crate) fn list_row(
    mark: Element,
    title: impl Into<String>,
    time: impl Into<String>,
    preview: Element,
    live: bool,
    t: &Theme,
) -> Element {
    let mut when = row().gap(6.0);
    if live {
        when = when.with_child(live_dot(t));
    }
    when = when.with_child(text(time).size(fs_sm()).fg(t.text_muted));
    row().gap(12.0).with_child(mark).with_child(
        col()
            .grow(1.0)
            .gap(2.0)
            .with_child(
                row()
                    .gap(8.0)
                    .with_child(
                        text(title)
                            .size(fs_md())
                            .bold()
                            .fg(t.text)
                            .lines(1)
                            .grow(1.0),
                    )
                    .with_child(when),
            )
            .with_child(preview),
    )
}

/// The quiet line under a chat's title: the approvals waiting, else what its agent is doing or
/// its model.
fn preview(chat: &Chat, waiting: usize, t: &Theme) -> Element {
    let line = |words: String, tint| text(words).size(fs_sm()).fg(tint).lines(1);
    if waiting > 0 {
        return row()
            .gap(6.0)
            .with_child(line(waiting_words(waiting), t.warning).grow(1.0))
            .with_child(approval_badge(waiting, t));
    }
    match chat.status {
        ChatStatus::Running => line("Working\u{2026}".to_string(), t.text_muted),
        ChatStatus::Error => line("Failed".to_string(), t.danger),
        ChatStatus::Idle => line(model_name(&chat.agent, chat.model.as_deref()), t.text_muted),
    }
}

/// The content of chat `chat`'s row in a list, with `waiting` approvals in it.
#[must_use]
pub(crate) fn chat_row(chat: &Chat, waiting: usize, now: u64, t: &Theme) -> Element {
    let live = chat.status == ChatStatus::Running;
    let time = if live {
        "Now".to_string()
    } else {
        ago_ms(chat.updated_at, now)
    };
    let glyph = if chat.pinned {
        "push-pin"
    } else if chat.archived_at.is_some() {
        "archive"
    } else {
        "chat-circle"
    };
    list_row(
        mark(glyph, t),
        title_of(chat),
        time,
        preview(chat, waiting, t),
        live && waiting == 0,
        t,
    )
}

/// The tappable box a list row's content sits in.
#[must_use]
pub(crate) fn list_item(key: String, content: Element, t: &Theme) -> Element {
    col()
        .with_key(key)
        .pad_h(16.0)
        .pad_v(10.0)
        .press(t.bg_hover)
        .with_child(content)
}

/// Why a list has nothing in it.
#[must_use]
pub(crate) fn empty_state(words: &str, t: &Theme) -> Element {
    text(words)
        .with_key("empty")
        .size(fs_md())
        .fg(t.text_muted)
        .prop("text_align", "center")
        .pad(24.0)
}

/// A search field holding `query`, with a button that clears it while it holds text.
#[must_use]
pub(crate) fn search_field(
    query: &str,
    seq: u64,
    placeholder: &str,
    focused: bool,
    cx: &App,
    typed: impl Fn(&mut Shell, String, &mut Cx<'_>) + 'static,
    clear: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
) -> Element {
    let t = theme(cx);
    let mut field = row()
        .h(TOUCH)
        .bg(t.bg_input)
        .radius(TOUCH / 2.0)
        .pad_left(14.0)
        .gap(8.0)
        .with_child(icon("magnifying-glass", 18.0, t.text_muted))
        .with_child(
            input(query, seq)
                .grow(1.0)
                .size(fs_md())
                .fg(t.text)
                .prop("placeholder", placeholder)
                .prop("placeholder_color", color(t.text_muted))
                .prop("action", "search")
                .prop("focused", focused)
                .on_text(typed)
                .on_submit(|_, _| loom_android::call("keyboard_hide", "")),
        );
    if query.is_empty() {
        field = field.pad_right(14.0);
    } else {
        field = field.with_child(
            row()
                .w(TOUCH)
                .h(TOUCH)
                .justify("center")
                .label("Clear search")
                .with_child(icon("x", 16.0, t.text_muted))
                .tap(clear),
        );
    }
    field
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approval(chat_id: &str, id: &str) -> PendingApproval {
        PendingApproval {
            chat_id: chat_id.into(),
            message_id: "message".into(),
            id: id.into(),
            title: "Approval".into(),
            detail: String::new(),
        }
    }

    #[test]
    fn approvals_are_counted_by_chat() {
        let counts = approval_counts(&[approval("a", "1"), approval("a", "2"), approval("b", "3")]);
        assert_eq!(counts.get("a"), Some(&2));
        assert_eq!(counts.get("b"), Some(&1));
        assert_eq!(counts.get("c"), None);
    }

    #[test]
    fn waiting_words_count_the_approvals() {
        assert_eq!(waiting_words(1), "Needs approval");
        assert_eq!(waiting_words(3), "3 approvals waiting");
    }
}
