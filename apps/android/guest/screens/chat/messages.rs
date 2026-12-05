//! The chat's messages: the person's in bubbles at the right, the agent's as formatted text with
//! its tool runs folded, its approvals and errors, and markers where the context was compacted.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::ops::Range;

use gpui::App;
use loom_core::Element;
use patchwork_client::Session;
use patchwork_design_theme::chat::image_markdown::without_image_markdown;
use patchwork_design_theme::text::format_tokens;
use patchwork_design_theme::{fs_lg, fs_sm, fs_xl, fs_xs, radius_lg, radius_sm, theme};
use patchwork_model::goal::{Upkeep, upkeep};
use patchwork_mobile::shared::count;
use patchwork_mobile::shared::time::{needs_stamp, now_ms, stamp_ms};
use patchwork_protocol::messages::{ApprovalState, Message, MessageStatus, Part, Role, ToolStatus};

use super::markdown::{self, Block, Kind, Prose};
use super::{AWAY, NEAR_TOP, PAGE, WINDOW, mention, running};
use crate::shell::{Menu, MenuItem, Shell};
use crate::ui::{Ui as _, col, color, icon, row, scroll, text};

/// The most of a tool's output shown.
const TOOL_OUTPUT_MAX: usize = 4000;
/// The most lines of a tool's output shown.
const TOOL_OUTPUT_LINES: i64 = 16;
/// Room kept at the left of the person's bubble, in dp.
const BUBBLE_INSET: f32 = 48.0;
/// How far each nested list steps in, in dp.
const LIST_STEP: f32 = 16.0;

/// Where a request to compact the context stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Compaction {
    Compacting,
    Compacted,
    Stopped,
}

/// The text parts of `m`, a line between each.
pub(super) fn message_text(m: &Message) -> Cow<'_, str> {
    let mut texts = m.parts.iter().filter_map(|p| match p {
        Part::Text { text } => Some(text.as_str()),
        _ => None,
    });
    let Some(first) = texts.next() else {
        return Cow::Borrowed("");
    };
    let Some(second) = texts.next() else {
        return Cow::Borrowed(first);
    };
    let mut joined = format!("{first}\n{second}");
    for text in texts {
        joined.push('\n');
        joined.push_str(text);
    }
    Cow::Owned(joined)
}

/// Whether `m` is the person asking to compact the context.
pub(super) fn is_compact_message(m: &Message) -> bool {
    m.role == Role::User && upkeep(&message_text(m)) == Some(Upkeep::Compact)
}

fn has_substantive_content(m: &Message) -> bool {
    !m.attachments.is_empty()
        || m.parts.iter().any(|p| match p {
            Part::Text { text } => !text.trim().is_empty(),
            Part::Tool { .. }
            | Part::Approval { .. }
            | Part::Error { .. }
            | Part::Unknown { .. } => true,
            Part::Reasoning { .. } | Part::Plan { .. } => false,
        })
}

fn next_non_queued(messages: &[Message], ix: usize) -> Option<&Message> {
    messages
        .get(ix + 1..)?
        .iter()
        .find(|m| m.status != MessageStatus::Queued)
}

fn prev_non_queued(messages: &[Message], ix: usize) -> Option<&Message> {
    messages
        .get(..ix)?
        .iter()
        .rev()
        .find(|m| m.status != MessageStatus::Queued)
}

/// Where a compaction stands, from the reply after it, `next`, and whether the turn runs.
pub(super) fn compaction_state(next: Option<&Message>, running: bool) -> Compaction {
    match next.filter(|m| m.role == Role::Assistant) {
        Some(r) if has_substantive_content(r) => Compaction::Compacted,
        Some(r) if r.status == MessageStatus::Streaming => Compaction::Compacting,
        Some(r)
            if r.interrupted
                || matches!(r.status, MessageStatus::Failed | MessageStatus::Stopped) =>
        {
            Compaction::Stopped
        }
        Some(_) => Compaction::Compacted,
        None if running => Compaction::Compacting,
        None => Compaction::Stopped,
    }
}

/// Whether message `ix` is the empty reply to a compaction, which the marker stands for.
pub(super) fn is_hidden_compaction_reply(messages: &[Message], ix: usize) -> bool {
    let Some(m) = messages.get(ix) else {
        return false;
    };
    if m.role != Role::Assistant || has_substantive_content(m) {
        return false;
    }
    prev_non_queued(messages, ix).is_some_and(is_compact_message)
}

/// The context the chat held before compaction `ix`, in tokens, when known.
pub(super) fn context_before(messages: &[Message], ix: usize) -> Option<u64> {
    for m in messages.get(..ix)?.iter().rev() {
        if m.status == MessageStatus::Queued {
            continue;
        }
        if is_compact_message(m) {
            return None;
        }
        if let Some(tokens) = m.usage.as_ref().map(|u| u.context).filter(|&c| c > 0) {
            return Some(tokens);
        }
    }
    None
}

/// What the marker of a compaction says.
pub(super) fn compaction_text(state: Compaction, before: Option<u64>) -> String {
    match state {
        Compaction::Compacting => "Compacting context".to_string(),
        Compaction::Stopped => {
            "Compaction stopped \u{b7} context unchanged, send /compact to try again".to_string()
        }
        Compaction::Compacted => match before {
            Some(was) => format!("Context compacted \u{b7} was {} tokens", format_tokens(was)),
            None => "Context compacted".to_string(),
        },
    }
}

/// `text` on one line, its runs of whitespace each a space.
pub(super) fn single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a tool call shows: its summary, else its name.
pub(super) fn tool_label(name: &str, summary: &str) -> String {
    let s = single_line(summary);
    if !s.is_empty() {
        return s;
    }
    let n = single_line(name);
    if n.is_empty() {
        "Running tool\u{2026}".to_string()
    } else {
        n
    }
}

/// A tool's output, trimmed and cut at `TOOL_OUTPUT_MAX` bytes.
fn clip_tool_output(output: &str) -> Cow<'_, str> {
    let trimmed = output.trim();
    if trimmed.len() <= TOOL_OUTPUT_MAX {
        return Cow::Borrowed(trimmed);
    }
    let end = (0..=TOOL_OUTPUT_MAX)
        .rev()
        .find(|&i| trimmed.is_char_boundary(i))
        .unwrap_or(0);
    Cow::Owned(format!("{}\u{2026}", &trimmed[..end]))
}

/// Whether file `name` is a picture, by its extension.
pub(super) fn is_image_name(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "svg"
            | "bmp"
            | "tif"
            | "tiff"
            | "ico"
            | "heic"
            | "heif"
            | "avif"
    )
}

/// One tool call of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ToolCall<'a> {
    pub(super) name: &'a str,
    pub(super) summary: &'a str,
    pub(super) status: ToolStatus,
    pub(super) output: &'a str,
}

/// A block of the agent's reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Rich<'a> {
    Text(&'a str),
    /// Tool calls in a row, folded into one.
    Tools(Vec<ToolCall<'a>>),
    Approval {
        id: &'a str,
        title: &'a str,
        detail: &'a str,
        state: ApprovalState,
    },
    Error(&'a str),
    Unsupported,
}

/// The blocks `parts` show as, with tool calls in a row folded together and the reasoning and
/// plan left out.
pub(super) fn rich_blocks(parts: &[Part]) -> Vec<Rich<'_>> {
    let mut out: Vec<Rich<'_>> = Vec::new();
    for part in parts {
        let block = match part {
            Part::Text { text } => Rich::Text(text),
            Part::Tool {
                name,
                summary,
                status,
                output,
                ..
            } => {
                let call = ToolCall {
                    name,
                    summary,
                    status: *status,
                    output,
                };
                if let Some(Rich::Tools(calls)) = out.last_mut() {
                    calls.push(call);
                    continue;
                }
                Rich::Tools(vec![call])
            }
            Part::Approval {
                id,
                title,
                detail,
                state,
                ..
            } => Rich::Approval {
                id,
                title,
                detail,
                state: *state,
            },
            Part::Error { text } => Rich::Error(text),
            Part::Unknown { .. } => Rich::Unsupported,
            Part::Reasoning { .. } | Part::Plan { .. } => continue,
        };
        out.push(block);
    }
    out
}

/// A block of formatted text.
fn prose(p: &Prose, cx: &App) -> Element {
    let t = theme(cx);
    let (size, bold) = match p.kind {
        Kind::Heading(1) => (fs_xl(), true),
        Kind::Heading(_) => (fs_lg(), true),
        _ => (fs_lg(), false),
    };
    let mut body = text(p.text.clone())
        .size(size)
        .fg(if p.quote { t.text_muted } else { t.text });
    if bold {
        body = body.bold();
    }
    if !p.runs.is_empty() {
        body = body
            .prop("runs", p.runs_prop())
            .prop("links", p.links_prop())
            .prop("link_color", color(t.accent_text))
            .prop("code_background", color(t.bg_hover));
    }
    let body = match &p.kind {
        Kind::Item { marker, depth } => row()
            .align("start")
            .gap(8.0)
            .pad_left(LIST_STEP * *depth as f32)
            .with_child(text(marker.clone()).size(size).fg(t.text_muted))
            .with_child(body.grow(1.0)),
        _ => body,
    };
    if p.quote {
        col().pad_left(LIST_STEP).with_child(body)
    } else {
        body
    }
}

/// The blocks of Markdown `source`.
fn formatted(source: &str, cx: &App) -> Vec<Element> {
    let t = theme(cx);
    markdown::blocks(&without_image_markdown(source))
        .iter()
        .map(|block| match block {
            Block::Prose(p) => prose(p, cx),
            Block::Code(code) => col()
                .bg(t.bg_editor)
                .radius(radius_sm())
                .pad(12.0)
                .with_child(
                    text(code.clone())
                        .prop("font_family", "mono")
                        .size(fs_sm())
                        .fg(t.text),
                ),
        })
        .collect()
}

/// Toggles key `key` among the opened tool runs and outputs.
fn toggle(shell: &mut Shell, key: &str) {
    let open = &mut shell.screens.chat.open;
    if !open.remove(key) {
        open.insert(key.to_string());
    }
    shell.refresh();
}

/// A run of tool calls, `key` naming it: a heading that opens it, then its last call, or every
/// call while open.
fn tools(shell: &Shell, key: &str, calls: &[ToolCall<'_>], cx: &App) -> Element {
    let t = theme(cx);
    let open = shell.screens.chat.open.contains(key);
    let live = calls.iter().any(|c| c.status == ToolStatus::Running);
    let failed = calls
        .iter()
        .filter(|c| c.status == ToolStatus::Failed)
        .count();
    let total = count(calls.len(), "tool", "tools");
    let mut heading = row()
        .min_h(32.0)
        .gap(6.0)
        .label(if open { "Fold tools" } else { "Show tools" })
        .with_child(icon(
            if open { "caret-down" } else { "caret-right" },
            14.0,
            t.text_subtle,
        ))
        .with_child(
            text(if live {
                format!("Running {total}")
            } else {
                format!("Ran {total}")
            })
            .size(fs_sm())
            .fg(t.text_muted),
        );
    if failed > 0 {
        heading = heading.with_child(text(format!("{failed} failed")).size(fs_sm()).fg(t.danger));
    }
    let toggled = key.to_string();
    let mut block = col()
        .gap(4.0)
        .with_child(heading.tap(move |shell, _| toggle(shell, &toggled)));
    let first = if open {
        0
    } else {
        calls.len().saturating_sub(1)
    };
    for (ix, call) in calls.iter().enumerate().skip(first) {
        let out_key = format!("{key}:out:{ix}");
        let out_open = shell.screens.chat.open.contains(&out_key);
        let output = clip_tool_output(call.output);
        let (glyph, tint, fg) = match call.status {
            ToolStatus::Running => ("circle", t.accent_text, t.text),
            ToolStatus::Failed => ("x-circle", t.danger, t.danger),
            _ => ("check", t.text_subtle, t.text_muted),
        };
        let mut call_row = row()
            .min_h(28.0)
            .gap(8.0)
            .with_key(format!("call-{ix}"))
            .with_child(icon(glyph, 14.0, tint))
            .with_child(
                text(tool_label(call.name, call.summary))
                    .prop("font_family", "mono")
                    .size(fs_xs())
                    .fg(fg)
                    .lines(i64::from(!out_open))
                    .grow(1.0),
            );
        if !output.is_empty() {
            call_row = call_row
                .with_child(icon(
                    if out_open {
                        "caret-down"
                    } else {
                        "caret-right"
                    },
                    12.0,
                    t.text_subtle,
                ))
                .tap(move |shell, _| toggle(shell, &out_key));
        }
        block = block.with_child(call_row);
        if out_open && !output.is_empty() {
            block = block.with_child(
                col()
                    .bg(t.bg_editor)
                    .radius(radius_sm())
                    .pad(8.0)
                    .with_child(
                        text(output.into_owned())
                            .prop("font_family", "mono")
                            .size(fs_xs())
                            .lines(TOOL_OUTPUT_LINES)
                            .fg(if call.status == ToolStatus::Failed {
                                t.danger
                            } else {
                                t.text_muted
                            }),
                    ),
            );
        }
    }
    block
}

/// An approval the agent asked for in message `message_id`, with Allow and Deny while it waits.
fn approval(
    message_id: &str,
    id: &str,
    title: &str,
    detail: &str,
    state: ApprovalState,
    cx: &App,
) -> Element {
    let t = theme(cx);
    match state {
        ApprovalState::Allowed | ApprovalState::Denied => {
            let said = if state == ApprovalState::Allowed {
                "Allowed"
            } else {
                "Denied"
            };
            return text(format!("{said} \u{b7} {}", single_line(title)))
                .size(fs_sm())
                .fg(t.text_muted);
        }
        ApprovalState::Pending | ApprovalState::Unknown => {}
    }
    let waiting = Session::get(cx)
        .approvals
        .list
        .iter()
        .find(|a| a.message_id == message_id && a.id == id)
        .cloned();
    let mut card = col()
        .bg(t.bg_panel)
        .radius(radius_lg())
        .pad(12.0)
        .gap(8.0)
        .with_child(
            text("Waiting for approval")
                .size(fs_sm())
                .bold()
                .fg(t.warning),
        )
        .with_child(text(title.to_string()).size(fs_lg()).fg(t.text));
    if !detail.trim().is_empty() {
        card = card.with_child(
            text(detail.trim().to_string())
                .prop("font_family", "mono")
                .size(fs_xs())
                .fg(t.text_muted)
                .lines(8),
        );
    }
    if let Some(waiting) = waiting.filter(|_| state == ApprovalState::Pending) {
        card = card.with_child(crate::screens::approvals::answers(waiting, cx));
    }
    card
}

/// The files a message was sent with: a mentioned chat by its title, which opens it, and any
/// other file by its name.
fn sent_files(names: &[String], cx: &App) -> Element {
    let t = theme(cx);
    let mut files = col().gap(4.0);
    for (ix, name) in names.iter().enumerate() {
        if let Some(title) = name.strip_suffix(" chat.md") {
            let name = name.clone();
            files = files.with_child(
                text(format!("# {title}"))
                    .with_key(format!("file-{ix}"))
                    .size(fs_lg())
                    .fg(t.accent_text)
                    .lines(1)
                    .tap(move |shell, cx| {
                        let id = Session::get(cx)
                            .chats
                            .list
                            .iter()
                            .find(|c| mention::context_name(c) == name)
                            .map(|c| c.id.clone());
                        if let Some(id) = id {
                            super::switch_to(shell, id, cx);
                        }
                    }),
            );
            continue;
        }
        files = files.with_child(
            row()
                .with_key(format!("file-{ix}"))
                .gap(6.0)
                .with_child(icon(
                    if is_image_name(name) {
                        "image"
                    } else {
                        "paperclip"
                    },
                    14.0,
                    t.text_muted,
                ))
                .with_child(
                    text(name.clone())
                        .size(fs_sm())
                        .fg(t.text_muted)
                        .lines(1)
                        .grow(1.0),
                ),
        );
    }
    files
}

/// Message `m`'s body: the person's bubble, or the agent's blocks.
fn body(shell: &Shell, m: &Message, cx: &App) -> Element {
    let t = theme(cx);
    if m.role == Role::User {
        let shown = without_image_markdown(&message_text(m));
        let mut bubble = col().bg(t.bubble).radius(radius_lg()).pad(12.0).gap(8.0);
        if !shown.trim().is_empty() {
            bubble = bubble.with_child(text(shown.trim().to_string()).size(fs_lg()).fg(t.text));
        }
        if !m.attachments.is_empty() {
            bubble = bubble.with_child(sent_files(&m.attachments, cx));
        }
        return col().align("end").pad_left(BUBBLE_INSET).with_child(bubble);
    }
    let mut blocks = col().gap(12.0);
    for (ix, block) in rich_blocks(&m.parts).into_iter().enumerate() {
        let element = match block {
            Rich::Text(source) => col().gap(8.0).with_children(formatted(source, cx)),
            Rich::Tools(calls) => tools(shell, &format!("{}:{ix}", m.id), &calls, cx),
            Rich::Approval {
                id,
                title,
                detail,
                state,
            } => approval(&m.id, id, title, detail, state, cx),
            Rich::Error(message) => col()
                .gap(4.0)
                .with_child(text("Error").size(fs_sm()).bold().fg(t.danger))
                .with_child(text(message.to_string()).size(fs_lg()).fg(t.danger)),
            Rich::Unsupported => text("Unsupported content \u{b7} update Patchwork to view")
                .size(fs_sm())
                .fg(t.text_muted),
        };
        blocks = blocks.with_child(element.with_key(format!("block-{ix}")));
    }
    if !m.attachments.is_empty() {
        blocks = blocks.with_child(sent_files(&m.attachments, cx));
    }
    blocks
}

/// Message `ix`'s row, under a day stamp when the day changed; `None` for a queued message and
/// the reply a compaction marker stands for.
fn message_row(
    shell: &Shell,
    messages: &[Message],
    ix: usize,
    now: u64,
    cx: &App,
) -> Option<Element> {
    let t = theme(cx);
    let m = messages.get(ix)?;
    if m.status == MessageStatus::Queued || is_hidden_compaction_reply(messages, ix) {
        return None;
    }
    let mut out = col().gap(12.0).with_key(format!("m:{}", m.id));
    let before = prev_non_queued(messages, ix).map(|b| b.created_at);
    if needs_stamp(before, m.created_at) {
        out = out.with_child(
            text(stamp_ms(m.created_at, now))
                .size(fs_xs())
                .fg(t.text_subtle)
                .prop("text_align", "center")
                .fill_w(),
        );
    }
    if is_compact_message(m) {
        let state = compaction_state(next_non_queued(messages, ix), running(cx));
        return Some(
            out.with_child(
                text(compaction_text(state, context_before(messages, ix)))
                    .size(fs_xs())
                    .fg(t.text_muted)
                    .prop("text_align", "center")
                    .fill_w(),
            ),
        );
    }
    let copied = message_text(m).trim().to_string();
    let mut content = body(shell, m, cx);
    if !copied.is_empty() {
        content = content.long_press(move |shell, _| {
            let copied = copied.clone();
            shell.show_menu(Menu {
                title: None,
                items: vec![MenuItem::new("copy", "Copy", move |shell, cx| {
                    loom_android::call("copy", &copied);
                    shell.toast("Copied", None, cx);
                })],
            });
        });
    }
    Some(out.with_child(content))
}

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
    let mut rows = col().pad_h(16.0).pad_top(8.0).pad_bottom(16.0).gap(16.0);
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

#[cfg(test)]
pub(super) mod tests {
    use patchwork_protocol::messages::Usage;

    use super::*;

    /// A message from `role` in state `status` made of `parts`.
    pub(in crate::screens::chat) fn sample(
        role: Role,
        status: MessageStatus,
        parts: Vec<Part>,
    ) -> Message {
        Message {
            id: "m".into(),
            chat_id: "c".into(),
            role,
            parts,
            status,
            files: Vec::new(),
            attachments: Vec::new(),
            created_at: 0,
            ended_at: None,
            usage: None,
            interrupted: false,
            background: Vec::new(),
        }
    }

    /// A text part.
    pub(in crate::screens::chat) fn said(text: &str) -> Part {
        Part::Text { text: text.into() }
    }

    /// A tool call summarized `summary` in state `status`.
    pub(in crate::screens::chat) fn tool(summary: &str, status: ToolStatus) -> Part {
        Part::Tool {
            id: summary.into(),
            name: "Bash".into(),
            summary: summary.into(),
            status,
            output: String::new(),
        }
    }

    #[test]
    fn tool_calls_in_a_row_fold_and_reasoning_does_not_split_them() {
        let parts = vec![
            said("a"),
            tool("ls", ToolStatus::Done),
            Part::Reasoning { text: "hm".into() },
            tool("cat", ToolStatus::Failed),
            said("b"),
            tool("rm", ToolStatus::Running),
            Part::Unknown { kind: "new".into() },
        ];
        let blocks = rich_blocks(&parts);
        assert_eq!(blocks.len(), 5);
        assert_eq!(blocks[0], Rich::Text("a"));
        assert!(
            matches!(&blocks[1], Rich::Tools(calls) if calls.len() == 2 && calls[1].status == ToolStatus::Failed)
        );
        assert!(matches!(&blocks[3], Rich::Tools(calls) if calls.len() == 1));
        assert_eq!(blocks[4], Rich::Unsupported);
    }

    #[test]
    fn tool_labels_prefer_the_summary_on_one_line() {
        assert_eq!(single_line("  a\n  b\tc "), "a b c");
        assert_eq!(tool_label("Bash", "ls\n -la"), "ls -la");
        assert_eq!(tool_label("Bash", "  "), "Bash");
        assert_eq!(tool_label("", ""), "Running tool\u{2026}");
    }

    #[test]
    fn long_tool_output_is_cut_at_a_character() {
        let long = "\u{e9}".repeat(TOOL_OUTPUT_MAX);
        let clipped = clip_tool_output(&long);
        assert!(clipped.ends_with('\u{2026}'));
        assert!(clipped.len() <= TOOL_OUTPUT_MAX + '\u{2026}'.len_utf8());
        assert_eq!(clip_tool_output("  short \n"), "short");
    }

    #[test]
    fn compaction_follows_its_reply() {
        let compact = sample(Role::User, MessageStatus::Complete, vec![said("/compact")]);
        assert!(is_compact_message(&compact));
        let streaming = sample(Role::Assistant, MessageStatus::Streaming, Vec::new());
        let stopped = sample(Role::Assistant, MessageStatus::Stopped, Vec::new());
        let done = sample(Role::Assistant, MessageStatus::Complete, vec![said("ok")]);
        assert_eq!(
            compaction_state(Some(&streaming), true),
            Compaction::Compacting
        );
        assert_eq!(compaction_state(Some(&stopped), false), Compaction::Stopped);
        assert_eq!(compaction_state(Some(&done), false), Compaction::Compacted);
        assert_eq!(compaction_state(None, true), Compaction::Compacting);
        assert_eq!(compaction_state(None, false), Compaction::Stopped);
        assert_eq!(
            compaction_text(Compaction::Compacted, None),
            "Context compacted"
        );
    }

    #[test]
    fn the_empty_reply_to_a_compaction_hides_and_the_context_before_it_shows() {
        let mut earlier = sample(Role::Assistant, MessageStatus::Complete, vec![said("hi")]);
        earlier.usage = Some(Usage {
            context: 1200,
            ..Usage::default()
        });
        let messages = vec![
            earlier,
            sample(Role::User, MessageStatus::Complete, vec![said("/compact")]),
            sample(Role::Assistant, MessageStatus::Complete, Vec::new()),
        ];
        assert!(is_hidden_compaction_reply(&messages, 2));
        assert!(!is_hidden_compaction_reply(&messages, 0));
        assert_eq!(context_before(&messages, 1), Some(1200));
    }

    #[test]
    fn a_long_chat_shows_its_newest_page_and_grows_a_page_at_a_time() {
        assert_eq!(first_shown(10, 0), 0);
        assert_eq!(first_shown(PAGE * 3 + 5, 0), PAGE * 2 + 5);
        assert_eq!(first_shown(PAGE * 3 + 5, 1), PAGE + 5);
        assert_eq!(first_shown(PAGE * 3 + 5, 9), 0);
        assert_eq!(first_shown(PAGE, usize::MAX), 0);
    }

    #[test]
    fn a_long_chat_keeps_at_most_a_window_of_pages() {
        let len = PAGE * 10 + 5;
        assert_eq!(shown(len, 0), PAGE * 9 + 5..len);
        assert_eq!(shown(len, WINDOW - 1), PAGE * (10 - WINDOW) + 5..len);
        assert_eq!(shown(len, WINDOW), PAGE * (9 - WINDOW) + 5..PAGE * 9 + 5);
        assert_eq!(shown(len, 9), 5..PAGE * WINDOW + 5);
        assert_eq!(shown(len, 10), 0..PAGE * WINDOW);
        assert_eq!(shown(10, 4), 0..10);
    }

    #[test]
    fn pictures_are_known_by_their_extension() {
        assert!(is_image_name("shot.PNG"));
        assert!(is_image_name("a.heic"));
        assert!(!is_image_name("notes.md"));
        assert!(!is_image_name("png"));
    }
}
