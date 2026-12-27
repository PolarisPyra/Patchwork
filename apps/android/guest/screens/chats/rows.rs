//! The pieces the chat and project lists share: a chat's row and the search field.

use std::collections::HashMap;

use gpui::{App, Hsla};
use loom_core::Element;
use patchwork_client::PendingApproval;
use patchwork_ui::{Theme, fs_md, fs_sm, radius_sm, theme};
use crate::shared::time::ago_ms;
use crate::shared::{CHECK, MARK, RowStatus, TOUCH, model_name, title_of};
use patchwork_protocol::chats::{Chat, ChatStatus};

use crate::shell::Shell;
use crate::ui::{Cx, Ui as _, col, color, icon, input, row, text};

/// How many approvals wait in each chat, by chat id.
#[must_use]
pub(crate) fn approval_counts(approvals: &[PendingApproval]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for approval in approvals {
        let key = approval
            .parent_chat_id
            .as_deref()
            .unwrap_or(&approval.chat_id);
        *counts.entry(key.to_string()).or_insert(0) += 1;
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

#[must_use]
pub(crate) fn row_title(
    title: impl Into<String>,
    status: RowStatus,
    base_color: Hsla,
    base_bold: bool,
    t: &Theme,
) -> Element {
    let base = |el: Element| if base_bold { el.bold() } else { el };
    match status {
        RowStatus::Working => base(
            text(title)
                .size(fs_md())
                .fg(base_color)
                .prop("shimmer", true)
                .prop("shimmer_highlight", color(t.text))
                .prop("shimmer_fallback", color(t.accent_text))
                .lines(1)
                .grow(1.0),
        ),
        RowStatus::Waiting => text(title)
            .size(fs_md())
            .bold()
            .fg(t.warning)
            .lines(1)
            .grow(1.0),
        RowStatus::Failed => text(title)
            .size(fs_md())
            .bold()
            .fg(t.danger)
            .lines(1)
            .grow(1.0),
        RowStatus::Unread => text(title)
            .size(fs_md())
            .bold()
            .fg(t.success)
            .lines(1)
            .grow(1.0),
        RowStatus::Idle => base(text(title).size(fs_md()).fg(base_color).lines(1).grow(1.0)),
    }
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

#[must_use]
pub(crate) fn list_row(
    mark: Element,
    title: Element,
    time: impl Into<String>,
    preview: Element,
    t: &Theme,
) -> Element {
    let when = text(time).size(fs_sm()).fg(t.text_muted).lines(1);
    row().gap(12.0).with_child(mark).with_child(
        col()
            .grow(1.0)
            .gap(2.0)
            .with_child(row().gap(8.0).with_child(title).with_child(when))
            .with_child(preview),
    )
}

/// The quiet line under a chat's title: the approvals waiting, else what its agent is doing or
/// its model.
fn preview(chat: &Chat, waiting: usize, t: &Theme) -> Element {
    let line = |words: String, tint| text(words).size(fs_sm()).fg(tint).lines(1);
    if waiting > 0 {
        return line(waiting_words(waiting), t.text_muted);
    }
    match chat.status {
        ChatStatus::Running => line("Working\u{2026}".to_string(), t.text_muted),
        ChatStatus::Error => line("Failed".to_string(), t.text_muted),
        ChatStatus::Idle => line(model_name(&chat.agent, chat.model.as_deref()), t.text_muted),
    }
}

/// "Draft" before a chat's time while text waits in its composer.
#[must_use]
pub(crate) fn draft_label(chat: &Chat, t: &Theme) -> Option<Element> {
    chat.draft
        .as_deref()
        .is_some_and(|draft| !draft.trim().is_empty())
        .then(|| text("Draft").size(fs_sm()).fg(t.accent_text).lines(1))
}

/// The content of chat `chat`'s row in a list, with `waiting` approvals in it.
#[must_use]
pub(crate) fn chat_row(chat: &Chat, waiting: usize, now: u64, t: &Theme) -> Element {
    let status = RowStatus::of(chat, waiting, false);
    let time = ago_ms(chat.updated_at, now);
    let glyph = if chat.pinned {
        "push-pin"
    } else if chat.archived_at.is_some() {
        "archive"
    } else {
        "chat-circle"
    };
    let mut title = row()
        .grow(1.0)
        .shrink(1.0)
        .align("center")
        .gap(8.0)
        .with_child(row_title(title_of(chat), status, t.text, true, t));
    if let Some(label) = draft_label(chat, t) {
        title = title.with_child(label);
    }
    list_row(mark(glyph, t), title, time, preview(chat, waiting, t), t)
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

/// A list item for picking: a check circle in front of `content`, tapped or held to toggle.
#[must_use]
pub(crate) fn picked_item(
    key: String,
    id: &str,
    on: bool,
    content: Element,
    t: &Theme,
    toggle: fn(&mut Shell, &str, &App),
) -> Element {
    let (glyph, tint) = if on {
        ("check-circle-fill", t.accent)
    } else {
        ("circle", t.text_subtle)
    };
    let (tap, hold) = (id.to_string(), id.to_string());
    list_item(
        key,
        row()
            .gap(12.0)
            .with_child(icon(glyph, CHECK, tint).prop("appear", true).label(if on {
                "Selected"
            } else {
                "Not selected"
            }))
            .with_child(content.grow(1.0)),
        t,
    )
    .tap(move |shell, cx| toggle(shell, &tap, cx))
    .long_press(move |shell, cx| toggle(shell, &hold, cx))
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

/// Rows standing in for a list that has not arrived yet.
#[must_use]
pub(crate) fn placeholder_rows(t: &Theme) -> Element {
    let line =
        |width: f32, height: f32| col().w(width).h(height).radius(radius_sm()).bg(t.bg_panel);
    (0..6).fold(col().with_key("placeholder"), |rows, at| {
        let width = if at % 2 == 0 { 180.0 } else { 140.0 };
        rows.with_child(
            row()
                .pad_h(16.0)
                .pad_v(10.0)
                .gap(12.0)
                .with_child(col().w(MARK).h(MARK).radius(MARK / 2.0).bg(t.bg_panel))
                .with_child(
                    col()
                        .gap(8.0)
                        .with_child(line(width, 14.0))
                        .with_child(line(240.0, 12.0)),
                ),
        )
    })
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
                .prop("caret_color", color(t.accent))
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
                .radius(TOUCH / 2.0)
                .press(t.bg_hover)
                .label("Clear search")
                .with_child(icon("x", 16.0, t.text_muted))
                .tap(clear),
        );
    }
    field
}
