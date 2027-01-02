use std::collections::{BTreeMap};
use crate::shared::prefs::MobilePrefs;
use gpui::{App};
use loom_core::{Element};
use patchwork_ui::chat::image_markdown::{without_image_markdown};
use patchwork_ui::chat::turn_contents::{action_named, kinds_summary};
use patchwork_ui::{fs_lg, fs_sm, fs_xs, radius_sm, theme};
use crate::shared::TOUCH;
use patchwork_domain::chats::is_message_call;
use patchwork_protocol::messages::{ApprovalState, Part, Question, ToolImage, ToolStatus};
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

/// One step of a fold: a stretch of the agent's reasoning or a tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step<'a> {
    /// What the agent thought; `live` while it is still thinking it.
    Thought {
        text: &'a str,
        live: bool,
    },
    Call(ToolCall<'a>),
}

/// A block of the agent's reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Rich<'a> {
    /// Reply words; `live` while this trailing part is still streaming.
    Text {
        text: &'a str,
        live: bool,
    },
    /// A thought drawn as the reply's words, for an agent that talks in its thoughts. Unlike
    /// [`Rich::Text`] it is not read aloud.
    Thought {
        text: &'a str,
        live: bool,
    },
    /// Thoughts and tool calls in a row, in the order they came, folded into one.
    Work(Vec<Step<'a>>),
    /// A previewable image produced by a finished tool call, shown inline in the reply.
    Image {
        tool_id: &'a str,
        image: &'a ToolImage,
    },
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

/// The blocks `parts` show as, with thoughts and tool calls in a row folded together and the
/// plan left out; `streaming` tells whether the reply is still being written. With `thoughts`,
/// each thought is a block of words of its own between the folds, as the desktop shows them.
pub(super) fn rich_blocks(parts: &[Part], streaming: bool, thoughts: bool) -> Vec<Rich<'_>> {
    let mut out: Vec<Rich<'_>> = Vec::new();
    for (ix, part) in parts.iter().enumerate() {
        // Only the last part of a reply being written is still growing.
        let live = streaming && ix + 1 == parts.len();
        let block = match part {
            Part::Reasoning { text } if text.trim().is_empty() => continue,
            Part::Reasoning { text } if thoughts => Rich::Thought {
                text: text.trim(),
                live,
            },
            Part::Reasoning { text } => {
                let step = Step::Thought { text, live };
                if let Some(Rich::Work(steps)) = out.last_mut() {
                    steps.push(step);
                    continue;
                }
                Rich::Work(vec![step])
            }
            Part::Text { text } => Rich::Text { text, live },
            // A message to the person whose words have not arrived yet is a reply on its way,
            // which the activity line says, not a row.
            Part::Tool {
                name,
                summary,
                status: ToolStatus::Running,
                ..
            } if is_message_call(name, summary) => continue,
            Part::Tool {
                id,
                status: ToolStatus::Done,
                image: Some(image),
                ..
            } => Rich::Image { tool_id: id, image },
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
                if let Some(Rich::Work(steps)) = out.last_mut() {
                    steps.push(Step::Call(call));
                    continue;
                }
                Rich::Work(vec![Step::Call(call)])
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
            Part::Plan { .. } => continue,
        };
        out.push(block);
    }
    out
}

pub(super) fn formatted(source: &str, live: bool, cx: &App) -> Vec<Element> {
    let t = theme(cx);
    markdown::blocks(
        &without_image_markdown(source),
        fs_lg(),
        t.text,
        true,
        live,
        cx,
    )
}

/// Toggles key `key` among the opened tool runs and outputs.
pub(super) fn toggle(shell: &mut Shell, key: &str) {
    let open = &mut shell.screens.chat.open;
    if !open.remove(key) {
        open.insert(key.to_string());
    }
    shell.refresh();
}

/// A run of thoughts and tool calls, `key` naming it: one quiet line, the step under way while
/// the run is live and what it did once done, that opens to every step. A thought shows open when
/// the person asked to see thoughts.
pub(super) fn work(shell: &Shell, key: &str, steps: &[Step<'_>], cx: &App) -> Element {
    let t = theme(cx);
    let open = shell.screens.chat.open.contains(key) != MobilePrefs::get(cx).expand_tools;
    let live = steps.iter().rev().find_map(|s| match s {
        Step::Thought { live: true, .. } => Some("Thinking".to_string()),
        Step::Call(call) if call.status == ToolStatus::Running => {
            Some(tool_label(call.name, call.summary, call.status))
        }
        _ => None,
    });
    let summary = live.clone().unwrap_or_else(|| {
        kinds_summary(steps.iter().map(|s| match s {
            Step::Thought { .. } => None,
            Step::Call(call) => Some(action_named(call.name, call.summary)),
        }))
    });
    let heading_label = format!(
        "{summary}, {}",
        if open { "hide steps" } else { "show steps" }
    );
    let tint = if live.is_some() {
        t.text_muted
    } else {
        t.text_subtle
    };
    let heading = row()
        .min_h(TOUCH)
        .gap(8.0)
        .press(t.bg_hover)
        .label(&heading_label)
        .with_child(icon(
            if open { "caret-down" } else { "caret-right" },
            14.0,
            tint,
        ))
        .with_child(text(summary).size(fs_sm()).fg(tint).lines(1).grow(1.0));
    let toggled = key.to_string();
    let mut block = col()
        .gap(4.0)
        .with_child(heading.tap(move |shell, _| toggle(shell, &toggled)));
    if !open {
        return block;
    }
    let shown = MobilePrefs::get(cx).show_thoughts;
    for (ix, step) in steps.iter().enumerate() {
        let call = match step {
            Step::Thought { text: words, live } => {
                block = thought(shell, key, ix, words, *live, shown, block, cx);
                continue;
            }
            Step::Call(call) => call,
        };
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
                text(tool_label(call.name, call.summary, call.status))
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
                    tool_label(call.name, call.summary, call.status),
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

/// Thought `ix` of run `key` added to `block`: a Brain row that opens to what the agent thought,
/// open from the start when `shown`.
#[expect(
    clippy::too_many_arguments,
    reason = "one row of a fold, drawn from its parts"
)]
fn thought(
    shell: &Shell,
    key: &str,
    ix: usize,
    words: &str,
    live: bool,
    shown: bool,
    block: Element,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let thought_key = format!("{key}:out:{ix}");
    // With thoughts shown, a tap closes a thought instead of opening it.
    let open = shell.screens.chat.open.contains(&thought_key) != shown;
    let label = if live { "Thinking" } else { "Thought" };
    let thought_row = row()
        .min_h(TOUCH)
        .gap(8.0)
        .with_key(format!("call-{ix}"))
        .press(t.bg_hover)
        .label(&format!(
            "{label}, {}",
            if open { "hide thought" } else { "show thought" }
        ))
        .with_child(icon(
            "brain",
            14.0,
            if live { t.accent_text } else { t.text_subtle },
        ))
        .with_child(text(label).size(fs_xs()).fg(t.text_muted).grow(1.0))
        .with_child(icon(
            if open { "caret-down" } else { "caret-right" },
            14.0,
            t.text_subtle,
        ))
        .tap(move |shell, _| toggle(shell, &thought_key));
    let block = block.with_child(thought_row);
    if !open {
        return block;
    }
    block.with_child(
        col()
            .pad_left(22.0)
            .gap(6.0)
            .with_children(markdown::blocks(
                words.trim(),
                fs_sm(),
                t.text_muted,
                true,
                live,
                cx,
            )),
    )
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
