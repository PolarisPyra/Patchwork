//! The steps of a reply: each tool call and what it did.

// Rust guideline compliant 2026-11-28

use gpui::component::Sizable as _;
use gpui::component::collapsible::Collapsible;
use gpui::component::spinner::Spinner;
use crate::prelude::*;
use gpui::component::scroll::ScrollableElement as _;
use patchwork_client::AppState;
use std::ops::Range;
use gpui::base::SelectableText;
use gpui::{Div, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{Message, StepStatus};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{font_mono, fs_md, fs_sm, fs_xs, radius_sm, Theme};
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_icons::icon;
use patchwork_design_text::{markdown::markdown, markdown::markdown_part};
use patchwork_views_chat::{
    turn_contents::CommandResult, turn_contents::Entry, turn_contents::Step,
    turn_contents::action_of, turn_contents::command_result, turn_contents::details_of,
    turn_contents::entry_active, turn_contents::entry_label, turn_contents::lines_of,
    turn_contents::steps_of, turn_contents::work_key,
};
use super::{approvals, subagent_cards};
use crate::above_composer::proposed_plan;
use super::quilt::quilt_card;
use crate::transcript::message_list::compaction_marker;
use patchwork_views_chat::note_pill::note_pill;

/// Step `i` of a reply; of a group of calls only the calls in `part`, of a text only its bytes in
/// `part`.
pub(super) fn reply_step<W: ChatWindow>(
    w: &W,
    m: &Message,
    i: usize,
    part: Range<usize>,
    t: &Theme,
    cx: &mut Context<W>,
) -> Div {
    let steps = steps_of(m, w.shows_notes(cx));
    let Some(step) = steps.get(i) else {
        return div();
    };
    match step {
        Step::Text(text) => {
            let key = crate::transcript::message_list::text_key(&m.id, i, part.start);
            div()
                .when(part.start == 0, gpui::Styled::pt_0p5)
                .when(part.end >= text.len(), gpui::Styled::pb_2)
                .child(markdown_part(
                    text.get(part.clone()).unwrap_or_default(),
                    key,
                    part.start > 0,
                ))
        }
        Step::Plan(text) => div().pb_2().child(proposed_plan::proposed_plan(
            w,
            format!("{}-plan-{i}", m.id),
            text,
            t,
            cx,
        )),
        Step::Work(entries) => div()
            .flex()
            .flex_col()
            .when(part.end >= entries.len(), gpui::Styled::pb_2)
            .children(
                entries
                    .get(part)
                    .unwrap_or_default()
                    .iter()
                    .map(|e| entry_row(w, m, e, t, cx)),
            ),
        Step::Agents(tools) => subagent_cards::subagents(w, m, tools, t, cx),
        Step::Note(tool) => note_pill(m, i, tool, t),
        Step::Quilt(tool) => quilt_card(w, m, tool, t, cx),
        Step::Approvals(ids) => approvals::approvals(w, m, ids, t, cx),
        Step::Compaction(state) => div().pb_5().child(compaction_marker(
            SharedString::from(format!("compaction-{}-{i}", m.id)),
            *state,
            None,
            t,
        )),
    }
}

/// One call or block of reasoning: its icon, label, result and mark, and
/// its details below once opened.
pub(super) fn entry_row<W: ChatWindow>(
    w: &W,
    m: &Message,
    entry: &Entry,
    t: &Theme,
    cx: &mut Context<W>,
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
                .icon(gpui::component::IconName::LoaderCircle)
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
                        details_of(tool),
                    ))
                    .overflow_y_scrollbar()
                    .id(SharedString::from(format!("{key}-details-scroll"))),
            )
            .into_any_element(),
    });
    let (fg, group) = (t.text, SharedString::from(format!("step-{key}")));
    let toggle = key.clone();
    div().child(
        Collapsible::new()
            .open(open)
            .child(
                Button::new(SharedString::from(format!("step-{key}")))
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
                        if !w.transcript.open_steps.remove(&toggle) {
                            w.transcript.open_steps.insert(toggle.clone());
                        }
                        cx.notify();
                    })),
            )
            .when_some(details, Collapsible::content),
    )
}
