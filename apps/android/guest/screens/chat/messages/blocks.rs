use std::collections::{BTreeMap};
use gpui::{App};
use loom_core::{Element};
use patchwork_ui::chat::image_markdown::{without_image_markdown};
use patchwork_ui::{fs_lg, fs_sm, fs_xs, radius_sm, theme};
use crate::shared::{TOUCH, count};
use patchwork_domain::chats::is_message_call;
use patchwork_protocol::messages::{ApprovalState, Part, Question, ToolStatus};
use crate::shell::{Shell};
use crate::ui::{markdown, Ui as _, col, icon, row, text};

use super::text::{tool_label, clip_tool_output};
use super::{TOOL_OUTPUT_MAX, TOOL_OUTPUT_LINES};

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
            // A message to the person whose words have not arrived yet is a reply on its way,
            // which the activity line says, not a row.
            Part::Tool {
                name,
                summary,
                status: ToolStatus::Running,
                ..
            } if is_message_call(name, summary) => continue,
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

pub(super) fn formatted(source: &str, cx: &App) -> Vec<Element> {
    let t = theme(cx);
    markdown::blocks(&without_image_markdown(source), fs_lg(), t.text, true, cx)
}

/// Toggles key `key` among the opened tool runs and outputs.
pub(super) fn toggle(shell: &mut Shell, key: &str) {
    let open = &mut shell.screens.chat.open;
    if !open.remove(key) {
        open.insert(key.to_string());
    }
    shell.refresh();
}

/// A run of tool calls, `key` naming it: a heading that opens it, then its last call, or every
/// call while open.
pub(super) fn tools(shell: &Shell, key: &str, calls: &[ToolCall<'_>], cx: &App) -> Element {
    let t = theme(cx);
    let open = shell.screens.chat.open.contains(key);
    let live = calls.iter().any(|c| c.status == ToolStatus::Running);
    let failed = calls
        .iter()
        .filter(|c| c.status == ToolStatus::Failed)
        .count();
    let total = count(calls.len(), "tool", "tools");
    let heading_label = format!(
        "{} {total}{}, {}",
        if live { "Running" } else { "Ran" },
        if failed > 0 {
            format!(", {failed} failed")
        } else {
            String::new()
        },
        if open { "hide tools" } else { "show tools" }
    );
    let mut heading = row()
        .min_h(TOUCH)
        .gap(8.0)
        .press(t.bg_hover)
        .label(&heading_label)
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
                .press(t.bg_hover)
                .label(&format!(
                    "{}, {}",
                    tool_label(call.name, call.summary),
                    if out_open {
                        "hide output"
                    } else {
                        "show output"
                    }
                ))
                .with_child(icon(
                    if out_open {
                        "caret-down"
                    } else {
                        "caret-right"
                    },
                    14.0,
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
            let mut panel = col().bg(t.bg_editor).radius(radius_sm()).pad(12.0).gap(6.0);
            if truncated {
                panel = panel
                    .pad_top(0.0)
                    .with_child(show_all(full_key.clone(), full_open, cx));
            }
            block = block.with_child(panel.with_child(out_text));
        }
    }
    block
}

pub(super) fn show_all(key: String, full_open: bool, cx: &App) -> Element {
    let t = theme(cx);
    row().h(TOUCH).align("center").with_child(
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
            .tap(move |shell, _| toggle(shell, &key)),
    )
}
