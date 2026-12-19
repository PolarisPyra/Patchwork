//! The steps of a reply: each tool call and what it did.

use crate::window::Workspace;
use quilt::Sizable as _;
use quilt::Collapsible;
use patchwork_ui::icons::Spinner;
use quilt::ScrollableElement as _;
use patchwork_client::AppState;
use std::ops::Range;
use quilt_base::SelectableText;
use gpui::{Div, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{Message, StepStatus};
use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_md, fs_sm, fs_xs, radius_sm, Theme};
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use patchwork_ui::icons::icon;
use patchwork_ui::text::{markdown::markdown, markdown::markdown_part};
use patchwork_ui::chat::{
    turn_contents::CommandResult, turn_contents::Entry, turn_contents::Step,
    turn_contents::action_of, turn_contents::command_result, turn_contents::details_of,
    turn_contents::entry_active, turn_contents::entry_label, turn_contents::lines_of,
    turn_contents::local_url, turn_contents::count_of, turn_contents::steps_of,
    turn_contents::work_key,
};
use super::{approvals, subagent_cards, tool_cards};
use crate::chat::above_composer::proposed_plan;
use crate::chat::transcript::message_list::compaction_marker;
use patchwork_ui::chat::note_pill::note_pill;

/// Step `i` of a reply; of a group of calls only the calls in `part`, of a text only its bytes in
/// `part`.
pub(super) fn reply_step(
    w: &Workspace,
    m: &Message,
    i: usize,
    part: Range<usize>,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let notes = w.shows_notes(cx);
    let step = match crate::chat::transcript::message_list::plan_for(w, m, notes) {
        Some(plan) => plan.step(m, i),
        None => steps_of(m, notes).into_iter().nth(i),
    };
    let Some(step) = step else {
        return div();
    };
    match &step {
        Step::Text(text) | Step::Said(text) => {
            #[cfg(feature = "voice")]
            if let Some(spoken) =
                spoken_part(w, m, text.get(part.clone()).unwrap_or_default(), t, cx)
            {
                return div()
                    .when(part.start == 0, gpui::Styled::pt_0p5)
                    .when(part.start > 0, gpui::Styled::pt_2)
                    .when(part.end >= text.len(), gpui::Styled::pb_2)
                    .child(spoken);
            }
            let key = crate::chat::transcript::message_list::text_key(&m.id, i, part.start);
            div()
                .when(part.start == 0, gpui::Styled::pt_0p5)
                .when(part.end >= text.len(), gpui::Styled::pb_2)
                .child({
                    let body = markdown_part(
                        text.get(part.clone()).unwrap_or_default(),
                        key,
                        part.start > 0,
                    );
                    if w.composer_shown() {
                        let composer = w.composer.downgrade();
                        body.on_code_reply(move |code, lang, window, cx| {
                            if let Some(target) = composer.upgrade() {
                                target
                                    .update(cx, |draft, cx| draft.add_code(code, lang, window, cx));
                            }
                        })
                    } else {
                        body
                    }
                })
        }
        Step::Plan(text) => div().pb_2().child(proposed_plan::proposed_plan(
            w,
            format!("{}-plan-{i}", m.id),
            text,
            t,
            cx,
        )),
        Step::Work(entries) => work_strip(w, m, entries, part, t, cx),
        Step::Agents(tools) => subagent_cards::subagents(w, m, tools, t, cx),
        Step::Note(tool) => note_pill(m, i, tool, t),
        Step::Card(tool) => tool_cards::tool_card(m, i, tool, t, cx),
        Step::Approvals(ids) => approvals::approvals(w, m, ids, t, cx),
        Step::Compaction(state) => div().pb_5().child(compaction_marker(
            SharedString::from(format!("compaction-{}-{i}", m.id)),
            *state,
            None,
            t,
        )),
    }
}

/// Part of a reply's text while the reply is read aloud, its words lit as they are said, or
/// `None` when it is not being read or holds nothing that is.
#[cfg(feature = "voice")]
fn spoken_part(w: &Workspace, m: &Message, source: &str, t: &Theme, cx: &gpui::App) -> Option<Div> {
    let spoken = w.composer.read(cx).spoken(&m.id)?;
    let prose = crate::chat::composer::voice::engine::prose(source);
    let text = prose.trim();
    let first = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    // A part not queued to be read yet shows all its words still to come.
    let start = spoken.text.find(first);
    let lit = start.map_or(0, |start| spoken.at.saturating_sub(start));
    // Words said a moment ago come up to full color, unless motion is reduced.
    let fading: Vec<_> = match start {
        Some(start) if !cx.reduce_motion() => spoken
            .fading
            .iter()
            .filter(|(words, _)| words.start >= start)
            .map(|(words, along)| (words.start - start..words.end - start, *along))
            .collect(),
        _ => Vec::new(),
    };
    Some(crate::chat::composer::voice::spoken_text(
        text, lit, &fading, t,
    ))
}

pub(super) fn work_group_key(m: &Message, entries: &[Entry]) -> String {
    entries
        .first()
        .map_or_else(|| m.id.clone(), |e| format!("work:{}", work_key(m, e)))
}

fn work_heading(tools: usize, entries: usize) -> String {
    match (tools, entries) {
        (1, 1) => "Ran 1 tool".into(),
        (n, total) if n == total => format!("Ran {n} tools"),
        (_, total) => count_of(total),
    }
}

fn work_strip(
    w: &Workspace,
    m: &Message,
    entries: &[Entry],
    part: Range<usize>,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let key = work_group_key(m, entries);
    let open = w.transcript.open_work.contains(&key);
    let compact = AppState::get(cx).settings.compact_tools;
    let active = entries.iter().any(entry_active);
    let toggle = {
        let key = key.clone();
        cx.listener(move |w, _: &gpui::ClickEvent, _, cx| {
            if !w.transcript.open_work.remove(&key) {
                w.transcript.open_work.insert(key.clone());
            }
            w.transcript.work_toggles += 1;
            cx.notify();
        })
    };
    let tools = entries
        .iter()
        .filter(|e| matches!(e, Entry::Tool(_)))
        .count();
    // A dev server a shell command started, under the group's last part.
    let preview = (part.end >= entries.len())
        .then(|| {
            entries.iter().rev().find_map(|e| match e {
                Entry::Tool(tool) => local_url(tool),
                Entry::Thinking { .. } => None,
            })
        })
        .flatten()
        .map(|url| div().mt_1().flex().child(preview_link(&key, url, t, cx)));
    if compact && !open && !active {
        let summary = work_heading(tools, entries.len());
        let last_label = entries.last().map(entry_label);
        return div()
            .when(part.start == 0, gpui::Styled::pt_0p5)
            .when(part.end >= entries.len(), gpui::Styled::pb_1)
            .child(
                div()
                    .id(SharedString::from(format!("{key}-compact")))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .min_w_0()
                    .cursor_pointer()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .hover(|s| s.text_color(t.text_muted))
                    .on_click(toggle)
                    .child(icon(IconName::CaretRight, 12.))
                    .child(div().flex_none().child(summary))
                    .children(last_label.map(|label| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(font_mono())
                            .text_color(t.text_muted)
                            .child(format!("· {label}"))
                    })),
            )
            .children(preview);
    }
    let (head_click, strip_click) = if open {
        (Some(toggle), None)
    } else {
        (None, Some(toggle))
    };
    let heading = (part.start == 0).then(|| {
        div()
            .id(SharedString::from(format!("{key}-heading")))
            .flex()
            .items_center()
            .gap_1()
            .text_size(px(fs_xs()))
            .text_color(t.text_subtle)
            .cursor_pointer()
            .child(work_heading(tools, entries.len()))
            .child(icon(
                if open {
                    IconName::CaretDown
                } else {
                    IconName::CaretRight
                },
                12.,
            ))
    });
    let last = (!open).then(|| {
        div()
            .truncate()
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .children(entries.last().map(entry_label))
    });
    let rows: Vec<Div> = if open {
        entries
            .get(part.clone())
            .unwrap_or_default()
            .iter()
            .map(|e| entry_row(w, m, e, t, cx))
            .collect()
    } else {
        Vec::new()
    };
    let strip = div()
        .id(SharedString::from(format!("{key}-strip")))
        .flex()
        .items_stretch()
        .min_w_0()
        .gap_3()
        .child(
            div()
                .flex_none()
                .w(px(2.))
                .rounded_full()
                .bg(t.border_strong),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .when(part.start == 0, gpui::Styled::pt_0p5)
                .when(part.end >= entries.len(), gpui::Styled::pb_0p5)
                .children(heading.map(|h| h.when_some(head_click, |h, f| h.on_click(f))))
                .children(last)
                .children(rows),
        )
        .when_some(strip_click, |d, f| d.cursor_pointer().on_click(f));
    div()
        .when(part.start == 0, gpui::Styled::pt_1)
        .when(part.end >= entries.len(), gpui::Styled::pb_2)
        .child(strip)
        .children(preview)
}

/// The action that opens a dev server a shell command started in the canvas's browser, for
/// agents that start servers themselves instead of with the preview tools.
pub(super) fn preview_link(
    key: &str,
    url: String,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> gpui::Stateful<Div> {
    let shown = url
        .split_once("://")
        .map_or(url.as_str(), |(_, rest)| rest)
        .trim_end_matches('/')
        .to_string();
    // Hover changes the text, never the surface.
    let hover = t.text;
    div()
        .id(SharedString::from(format!("{key}-preview")))
        .flex()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .cursor_pointer()
        .text_size(px(fs_sm()))
        .text_color(t.text_muted)
        .hover(move |s| s.text_color(hover))
        .child(icon(IconName::Globe, 14.))
        .child(div().flex_none().child("Open preview"))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(t.text_subtle)
                .child(shown),
        )
        .on_click(cx.listener(move |w, _, window, cx| {
            w.open_browser(Some(url.clone()), window, cx);
        }))
}

/// One call or block of reasoning: its icon, label, result and mark, and
/// its details below once opened.
pub(super) fn entry_row(
    w: &Workspace,
    m: &Message,
    entry: &Entry,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let key = work_key(m, entry);
    // With thoughts shown, a click closes a thought instead of opening it.
    let shown = AppState::get(cx).settings.show_thoughts && matches!(entry, Entry::Thinking { .. });
    let open = w.transcript.open_steps.contains(&key) != shown;
    let label = entry_label(entry);
    // A reply that stopped leaves its last steps at rest.
    let active = m.is_streaming() && entry_active(entry);
    let glyph = match entry {
        Entry::Thinking { .. } => IconName::Brain,
        Entry::Tool(tool) => action_of(tool).icon(),
    };
    let pill = |text: String, color: gpui::Hsla| {
        div()
            .flex_none()
            .rounded(px(radius_sm()))
            .bg(t.text_tint_8)
            .px_1p5()
            .font_family(font_mono())
            .text_size(px(fs_xs()))
            .line_height(px(18.))
            .text_color(color)
            .child(text)
    };
    let result = match entry {
        Entry::Tool(tool) => {
            if let Some((added, removed)) = lines_of(tool) {
                Some(
                    div()
                        .flex()
                        .gap_1()
                        .child(pill(format!("+{added}"), t.success))
                        .child(pill(format!("−{removed}"), t.danger))
                        .into_any_element(),
                )
            } else {
                command_result(tool).map(|r| match r {
                    CommandResult::Exit(code) => {
                        pill(format!("exit {code}"), t.danger).into_any_element()
                    }
                    CommandResult::Tests { passed, failed } => {
                        let (text, color) = if failed > 0 {
                            (format!("{failed} failed"), t.danger)
                        } else {
                            (format!("{passed} passed"), t.success)
                        };
                        pill(text, color).into_any_element()
                    }
                })
            }
        }
        Entry::Thinking { .. } => None,
    };
    let mark = match entry {
        _ if active => Some(
            Spinner::new()
                .with_size(gpui::px(15.))
                .color(t.accent_text)
                .into_any_element(),
        ),
        Entry::Tool(tool) if tool.status == StepStatus::Error => Some(
            icon(IconName::XBold, 14.)
                .text_color(t.danger)
                .into_any_element(),
        ),
        Entry::Tool(tool) if tool.status == StepStatus::Done => Some(
            icon(IconName::CheckBold, 14.)
                .text_color(t.success)
                .into_any_element(),
        ),
        _ => None,
    };
    let details = open.then(|| match entry {
        Entry::Thinking { text, .. } => div()
            .ml_7()
            .mt_0p5()
            .mb_1()
            .text_size(px(fs_sm()))
            .text_color(t.text_muted)
            .child(markdown(text.to_string(), format!("{key}-thinking")))
            .into_any_element(),
        Entry::Tool(tool) => div()
            .ml_7()
            .mt_0p5()
            .mb_1()
            .rounded(px(radius_sm()))
            .overflow_hidden()
            .bg(t.bg_editor)
            .child(
                div()
                    .id(SharedString::from(format!("{key}-details")))
                    .max_h_64()
                    .px_2()
                    .py_1p5()
                    .font_family(font_mono())
                    .text_size(px(fs_sm()))
                    .text_color(t.text_muted)
                    // Tool output reads like code: a drag marks it, and it copies as it is.
                    .child(SelectableText::new(
                        SharedString::from(format!("{key}-details-text")),
                        details_of(
                            tool,
                            w.transcript.whole_outputs.get(&key).map(String::as_str),
                        ),
                    ))
                    .overflow_y_scrollbar()
                    .id(SharedString::from(format!("{key}-details-scroll"))),
            )
            .into_any_element(),
    });
    let (fg, group) = (t.text, SharedString::from(format!("step-{key}")));
    let toggle = key.clone();
    // A call whose output the chat holds only part of has the rest read as its step opens.
    let cut = match entry {
        Entry::Tool(tool) if tool.output_cut => Some(m.id.clone()),
        _ => None,
    };
    div().child(
        Collapsible::new()
            .open(open)
            .child(
                patchwork_ui::button(SharedString::from(format!("step-{key}")))
                    .custom(ButtonCustomVariant::new(cx).foreground(fg))
                    .accessibility_label(label.clone())
                    .group(group.clone())
                    .aria_expanded(open)
                    .min_h_6()
                    .w_full()
                    .h_auto()
                    .px_0()
                    .py_0p5()
                    .text_color(t.text_muted)
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(px(fs_md()))
                            .child(
                                div()
                                    .w_6()
                                    .flex_none()
                                    .flex()
                                    .opacity(0.85)
                                    .child(icon(glyph, 17.)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().min_w_0().truncate().child(label))
                                    .child(div().flex_1())
                                    .children(result)
                                    .child(
                                        div()
                                            .w_4()
                                            .flex_none()
                                            .flex()
                                            .justify_center()
                                            .children(mark),
                                    ),
                            )
                            .child(
                                div()
                                    .invisible()
                                    .group_hover(group, gpui::Styled::visible)
                                    .text_color(t.text_subtle)
                                    .child(icon(
                                        if open {
                                            IconName::CaretDown
                                        } else {
                                            IconName::CaretRight
                                        },
                                        12.,
                                    )),
                            ),
                    )
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if w.transcript.open_steps.remove(&toggle) {
                            w.transcript.whole_outputs.remove(&toggle);
                        } else {
                            w.transcript.open_steps.insert(toggle.clone());
                            if let Some(message) = &cut {
                                w.read_whole_output(message, &toggle, cx);
                            }
                        }
                        cx.notify();
                    })),
            )
            .when_some(details, Collapsible::content),
    )
}
