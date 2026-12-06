//! The chat's messages: the person's in bubbles at the right, the agent's as formatted text with
//! its tool runs folded, its approvals and errors, and markers where the context was compacted.

// Rust guideline compliant 2026-10-09

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use gpui::App;
use loom_core::Element;
use patchwork_client::{PendingApproval, Session};
use patchwork_design_theme::chat::image_markdown::without_image_markdown;
use patchwork_design_theme::text::format_tokens;
use patchwork_design_theme::{fs_lg, fs_sm, fs_xl, fs_xs, radius_lg, radius_sm, theme};
use patchwork_model::goal::{Upkeep, upkeep};
use patchwork_mobile::shared::{TOUCH, count};
use patchwork_mobile::shared::time::{needs_stamp, now_ms, stamp_ms};
use patchwork_protocol::messages::{
    ApprovalState, Message, MessageStatus, Part, Question, Role, ToolStatus,
};

use super::chips::{sent_chats, with_chips};
use super::markdown::{self, Block, Kind, Prose};
use super::{AWAY, NEAR_TOP, PAGE, WINDOW, mention, running};
use crate::shell::{Menu, MenuItem, Shell};
use crate::ui::{Ui as _, col, color, icon, row, scroll, spacer, text};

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
        questions: &'a [Question],
        answers: &'a BTreeMap<String, Vec<String>>,
        state: ApprovalState,
        secret: bool,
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
                questions,
                answers,
                state,
                secret,
            } => Rich::Approval {
                id,
                title,
                detail,
                questions,
                answers,
                state: *state,
                secret: *secret,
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
        .fg(if p.quote { t.text_muted } else { t.text })
        .prop("selectable", true);
    if bold {
        body = body.bold();
    }
    if !p.runs.is_empty() {
        body = body
            .prop("runs", p.runs_prop().to_owned())
            .prop("links", p.links_prop().to_owned())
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

thread_local! {
    static BLOCK_CACHE: RefCell<HashMap<String, Arc<Vec<Block>>>> = RefCell::new(HashMap::new());
}

const BLOCK_CACHE_LIMIT: usize = 256;

fn cached_blocks(source: &str) -> Arc<Vec<Block>> {
    BLOCK_CACHE.with(|cache| {
        if let Some(hit) = cache.borrow().get(source) {
            return Arc::clone(hit);
        }
        let parsed = Arc::new(markdown::blocks(&without_image_markdown(source)));
        let mut map = cache.borrow_mut();
        if map.len() >= BLOCK_CACHE_LIMIT {
            map.clear();
        }
        map.insert(source.to_owned(), Arc::clone(&parsed));
        parsed
    })
}

/// The blocks of Markdown `source`.
fn formatted(source: &str, cx: &App) -> Vec<Element> {
    let t = theme(cx);
    cached_blocks(source)
        .iter()
        .map(|block| match block {
            Block::Prose(p) => prose(p, cx),
            Block::Code(code) => {
                let copied = code.clone();
                col()
                    .bg(t.bg_editor)
                    .radius(radius_sm())
                    .pad_h(12.0)
                    .pad_top(4.0)
                    .pad_bottom(12.0)
                    .gap(4.0)
                    .with_child(
                        row()
                            .h(TOUCH)
                            .align("center")
                            .with_child(spacer())
                            .with_child(
                                row()
                                    .h(TOUCH)
                                    .pad_h(8.0)
                                    .gap(6.0)
                                    .align("center")
                                    .radius(radius_sm())
                                    .press(t.bg_hover)
                                    .label("Copy code")
                                    .with_child(icon("copy", 14.0, t.text_muted))
                                    .with_child(text("Copy").size(fs_xs()).fg(t.text_muted))
                                    .tap(move |shell, cx| {
                                        Shell::copy(&copied, cx);
                                        shell.toast("Copied", None, cx);
                                    }),
                            ),
                    )
                    .with_child(
                        scroll()
                            .prop("axis", "horizontal")
                            .prop("grow", 0.0_f32)
                            .with_child(
                                text(code.clone())
                                    .prop("font_family", "mono")
                                    .prop("selectable", true)
                                    .size(fs_sm())
                                    .fg(t.text),
                            ),
                    )
            }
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
        .min_h(TOUCH)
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
            .min_h(TOUCH)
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
            let trimmed_full = call.output.trim();
            let line_count = trimmed_full.lines().count();
            let truncated = trimmed_full.len() > TOOL_OUTPUT_MAX
                || line_count > usize::try_from(TOOL_OUTPUT_LINES).unwrap_or(usize::MAX);
            let full_key = format!("{key}:out:{ix}:full");
            let full_open = shell.screens.chat.open.contains(&full_key);
            let shown_output = if full_open {
                trimmed_full.to_string()
            } else {
                output.into_owned()
            };
            let copied = trimmed_full.to_string();
            let mut actions = row().h(TOUCH).align("center").gap(4.0);
            if truncated {
                let toggle_key = full_key.clone();
                actions = actions.with_child(
                    row()
                        .h(TOUCH)
                        .pad_h(8.0)
                        .align("center")
                        .radius(radius_sm())
                        .press(t.bg_hover)
                        .label(if full_open { "Show less" } else { "Show all" })
                        .with_child(
                            text(if full_open { "Show less" } else { "Show all" })
                                .size(fs_xs())
                                .fg(t.accent_text),
                        )
                        .tap(move |shell, _| toggle(shell, &toggle_key)),
                );
            }
            actions = actions.with_child(spacer()).with_child(
                row()
                    .h(TOUCH)
                    .pad_h(8.0)
                    .gap(6.0)
                    .align("center")
                    .radius(radius_sm())
                    .press(t.bg_hover)
                    .label("Copy output")
                    .with_child(icon("copy", 14.0, t.text_muted))
                    .with_child(text("Copy").size(fs_xs()).fg(t.text_muted))
                    .tap(move |shell, cx| {
                        Shell::copy(&copied, cx);
                        shell.toast("Copied", None, cx);
                    }),
            );
            let mut out_text = text(shown_output)
                .prop("font_family", "mono")
                .prop("selectable", true)
                .size(fs_xs())
                .fg(if call.status == ToolStatus::Failed {
                    t.danger
                } else {
                    t.text_muted
                });
            if !full_open {
                out_text = out_text.lines(TOOL_OUTPUT_LINES);
            }
            block = block.with_child(
                col()
                    .bg(t.bg_editor)
                    .radius(radius_sm())
                    .pad_h(8.0)
                    .pad_bottom(8.0)
                    .gap(4.0)
                    .with_child(actions)
                    .with_child(out_text),
            );
        }
    }
    block
}

#[derive(Clone, Copy)]
struct ApprovalView<'a> {
    id: &'a str,
    title: &'a str,
    detail: &'a str,
    questions: &'a [Question],
    recorded_answers: &'a BTreeMap<String, Vec<String>>,
    state: ApprovalState,
    secret: bool,
}

fn approval(
    shell: &Shell,
    chat_id: &str,
    message_id: &str,
    view: ApprovalView<'_>,
    cx: &App,
) -> Element {
    let ApprovalView {
        id,
        title,
        detail,
        questions,
        recorded_answers,
        state,
        secret,
    } = view;
    let t = theme(cx);
    match state {
        ApprovalState::Allowed => {
            if !questions.is_empty() {
                let mut receipt = col().bg(t.bg_panel).radius(radius_lg()).pad(12.0).gap(8.0);
                for q in questions {
                    let answer = recorded_answers
                        .get(&q.id)
                        .map(|v| v.join(", "))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "Answered".to_string());
                    receipt = receipt.with_child(
                        col()
                            .gap(2.0)
                            .with_child(text(q.question.clone()).size(fs_sm()).bold().fg(t.text))
                            .with_child(text(answer).size(fs_sm()).fg(t.text_muted)),
                    );
                }
                return receipt;
            }
            return text(format!("Allowed \u{b7} {}", single_line(title)))
                .size(fs_sm())
                .fg(t.text_muted);
        }
        ApprovalState::Denied => {
            let said = if questions.is_empty() {
                "Denied"
            } else {
                "Dismissed"
            };
            let subject = questions.first().map_or(title, |q| q.question.as_str());
            return text(format!("{said} \u{b7} {}", single_line(subject)))
                .size(fs_sm())
                .fg(t.text_muted);
        }
        ApprovalState::Expired => {
            let subject = questions.first().map_or(title, |q| q.question.as_str());
            return text(format!("Expired \u{b7} {}", single_line(subject)))
                .size(fs_sm())
                .fg(t.text_muted);
        }
        ApprovalState::Unknown => {
            return text(single_line(title)).size(fs_sm()).fg(t.text_muted);
        }
        ApprovalState::Pending => {}
    }
    if secret {
        return col()
            .bg(t.bg_panel)
            .radius(radius_lg())
            .pad(12.0)
            .with_child(crate::screens::approvals::secret_notice(title, cx));
    }
    let waiting = Session::get(cx)
        .approvals
        .list
        .iter()
        .find(|a| a.message_id == message_id && a.id == id)
        .cloned();
    if !questions.is_empty() {
        let interactive = waiting.is_some();
        let pending = waiting.unwrap_or_else(|| PendingApproval {
            chat_id: chat_id.to_string(),
            message_id: message_id.to_string(),
            id: id.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
            questions: questions.to_vec(),
            secret: false,
            parent_chat_id: None,
        });
        return col()
            .bg(t.bg_panel)
            .radius(radius_lg())
            .pad(12.0)
            .with_child(crate::screens::approvals::questionnaire(
                shell,
                &pending,
                interactive,
                cx,
            ));
    }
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
    if let Some(waiting) = waiting {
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
        let shown = shown.trim();
        if !shown.is_empty() {
            let words = text(shown.to_string()).size(fs_lg()).fg(t.text);
            let chats = sent_chats(m, cx);
            bubble = bubble.with_child(with_chips(words, shown, &chats, cx));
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
                questions,
                answers,
                state,
                secret,
            } => approval(
                shell,
                &m.chat_id,
                &m.id,
                ApprovalView {
                    id,
                    title,
                    detail,
                    questions,
                    recorded_answers: answers,
                    state,
                    secret,
                },
                cx,
            ),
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
    let has_text = m
        .parts
        .iter()
        .any(|p| matches!(p, Part::Text { text } if !text.trim().is_empty()));
    let mut content = body(shell, m, cx);
    if has_text {
        let msg_id = m.id.clone();
        content = content.long_press(move |shell, _| {
            let msg_id = msg_id.clone();
            shell.show_menu(Menu {
                title: None,
                items: vec![MenuItem::new("copy", "Copy", move |_, cx| {
                    let copied = Session::get(cx)
                        .messages
                        .list
                        .iter()
                        .find(|m| m.id == msg_id)
                        .map(|m| message_text(m).trim().to_string())
                        .unwrap_or_default();
                    if !copied.is_empty() {
                        Shell::copy(&copied, cx);
                    }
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
                    .with_child(text(waiting.title.clone()).size(fs_lg()).fg(t.text));
                if !waiting.detail.trim().is_empty() {
                    card = card.with_child(
                        text(waiting.detail.trim().to_string())
                            .prop("font_family", "mono")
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
