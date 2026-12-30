use quilt::Disableable as _;
use quilt::ScrollableElement as _;
use quilt::button::ButtonVariants as _;
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, Stateful, Window, div, prelude::*, px};
use patchwork_ui::icons::{IconName, icon};
use patchwork_ui::text::markdown::markdown;
use patchwork_ui::{Theme, button, fs_md, fs_sm, fs_xs};

use crate::window::Workspace;

use super::parse::parse_option;
use super::rows::{choice_row, option_body, option_indicator, row_shortcut};
use super::{OWN_LABEL, Prompt, SHEET_RADIUS};

pub fn panel(
    w: &mut Workspace,
    t: &Theme,
    _window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Option<Stateful<Div>> {
    if let Some(prompt) = w.prompt() {
        return Some(choice_panel(w, &prompt, t, cx));
    }
    if let Some(question) = w.composer_question_title() {
        return Some(composer_answering_strip(question, t, cx));
    }
    let chat_id = w.chat.as_ref().map(|c| c.id.clone());
    let summary = w
        .choice_form
        .as_ref()
        .and_then(|f| f.receipt.as_ref())
        .filter(|r| r.chat_id == chat_id)
        .map(|r| r.summary.clone())?;
    Some(answered_receipt_strip(summary, t))
}

fn composer_answering_strip(
    question: String,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    div()
        .id("choices-in-composer")
        .role(Role::Status)
        .mb_2()
        .rounded(px(12.))
        .border_1()
        .border_color(t.accent.opacity(0.4))
        .bg(t.bg_accent_soft)
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    icon(IconName::PencilSimple, 14.)
                        .flex_none()
                        .text_color(t.accent_text),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(fs_sm()))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.accent_text)
                        .child("Answering"),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(fs_sm()))
                        .text_color(t.text)
                        .child(question),
                ),
        )
        .child(
            // Plain text, like the strip's own words, so it sits in the strip rather than on it.
            button("choices-back-to-options")
                .text()
                .flex_none()
                .accessibility_label("Return to options")
                .text_color(t.text_muted)
                .hover(|s| s.text_color(t.text))
                .child(div().text_size(px(fs_xs())).child("Return to options"))
                .on_click(cx.listener(|w, _, _, cx| w.back_to_options(cx))),
        )
}

fn answered_receipt_strip(summary: String, t: &Theme) -> Stateful<Div> {
    div()
        .id("choices-receipt")
        .role(Role::Status)
        .mb_2()
        .rounded(px(12.))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .size(px(20.))
                .flex_none()
                .rounded_full()
                .bg(t.success.opacity(0.16))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(IconName::Check, 12.).text_color(t.success)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .text_size(px(fs_sm()))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text)
                        .child("Answered"),
                )
                .child(div().flex_none().text_color(t.text_subtle).child("·"))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(t.text_muted)
                        .child(summary),
                ),
        )
}

fn choice_panel(
    w: &mut Workspace,
    prompt: &Prompt,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Stateful<Div> {
    let allow_own = w.composer_shown();
    let form = w.ensure_choice_form(&prompt.key);
    let cursor = form.cursor;
    let selected = form.selected.clone();
    let option_count = prompt.options.len();
    let rows = if allow_own {
        option_count + 1
    } else {
        option_count
    };
    let multi_select = prompt.multi_select;
    let current_single = (!multi_select).then(|| selected.first().copied()).flatten();

    let title_text = prompt
        .question
        .clone()
        .unwrap_or_else(|| "Choose a reply".into());
    let subtitle_text = if multi_select {
        Some("Select all that apply".to_string())
    } else {
        prompt.header.clone()
    };

    let step_badge = prompt.step.map(|(cur, total)| {
        let dots = (1..=total).map(|i| {
            let (width, color) = match i.cmp(&cur) {
                std::cmp::Ordering::Equal => (14., t.accent),
                std::cmp::Ordering::Less => (5., t.success),
                std::cmp::Ordering::Greater => (5., t.border_strong),
            };
            div().h(px(5.)).w(px(width)).rounded_full().bg(color)
        });
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(fs_xs()))
            .font_weight(FontWeight::BOLD)
            .text_color(t.text_muted)
            .child(format!("{cur} / {total}"))
            .child(div().flex().items_center().gap_1().children(dots))
    });

    let header = div()
        .px_4()
        .pt_3()
        .pb_2()
        .flex()
        .items_start()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(fs_md()))
                        .line_height(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.text)
                        .child(markdown(title_text, format!("prompt-q-{}", prompt.key))),
                )
                .when_some(subtitle_text, |col, sub| {
                    col.child(
                        div()
                            .text_size(px(fs_xs()))
                            .line_height(px(16.))
                            .text_color(t.text_muted)
                            .child(sub),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .flex_none()
                .children(step_badge)
                .child(
                    button("choices-dismiss")
                        .ghost()
                        .accessibility_label("Dismiss")
                        .size(px(24.))
                        .p_0()
                        .rounded(px(6.))
                        .text_color(t.text_muted)
                        .child(icon(IconName::X, 14.))
                        .on_click(cx.listener(|w, _, _, cx| w.dismiss_prompt(cx))),
                ),
        );

    let mut choice_rows: Vec<AnyElement> = prompt
        .options
        .iter()
        .enumerate()
        .map(|(i, raw_label)| {
            let parsed = parse_option(raw_label, prompt.descriptions.get(i).map(String::as_str));
            let is_selected = selected.contains(&i);
            let is_focused = multi_select && cursor == Some(i);
            let key = prompt.key.clone();
            choice_row(
                SharedString::from(format!("choices-row-{i}")),
                option_indicator(is_selected, multi_select, t),
                option_body(parsed, t),
                row_shortcut((i + 1).to_string(), !multi_select && is_selected, t),
                is_selected,
                is_focused,
                t,
            )
            .on_click(cx.listener(move |w, _, _, cx| w.toggle_choice(&key, i, multi_select, cx)))
            .into_any_element()
        })
        .collect();

    let own_selected = allow_own && !multi_select && current_single == Some(option_count);
    let own_focused = allow_own && multi_select && cursor == Some(option_count);
    if allow_own {
        let own_indicator = div()
            .size(px(15.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(
                icon(IconName::PencilSimple, 13.).text_color(if own_selected {
                    t.accent_text
                } else {
                    t.text_muted
                }),
            );
        let own_body = div()
            .w_full()
            .min_w_0()
            .text_size(px(fs_md()))
            .line_height(px(20.))
            .text_color(if own_selected { t.text } else { t.text_muted })
            .child(OWN_LABEL);
        choice_rows.push(
            choice_row(
                "choices-row-own".into(),
                own_indicator,
                own_body,
                row_shortcut(rows.to_string(), own_selected, t),
                own_selected,
                own_focused,
                t,
            )
            .mt_1()
            .on_click(cx.listener(|w, _, window, cx| w.write_own(window, cx)))
            .into_any_element(),
        );
    }

    let show_back = prompt.step.is_some_and(|(cur, _)| cur > 1);
    let is_last_step = prompt.step.is_none_or(|(cur, total)| cur >= total);
    let primary_verb = if is_last_step { "Send" } else { "Continue" };
    let verb_lower = if is_last_step { "send" } else { "continue" };
    let (hint_text, hint_emphasized) = if multi_select {
        let count = selected.len();
        if count > 0 {
            (
                format!("{count} selected · 1–{option_count} toggle · Enter send"),
                true,
            )
        } else {
            (format!("Pick one or more · 1–{option_count} toggle"), false)
        }
    } else if own_selected {
        ("Press Enter to write your own response".to_string(), true)
    } else if current_single.is_some() {
        (format!("Press Enter to {verb_lower}"), true)
    } else {
        (
            format!("1–{rows} pick · ↑↓ move · Enter {verb_lower} · Esc dismiss"),
            false,
        )
    };

    let primary_enabled = !selected.is_empty();
    let primary_label = if multi_select && !selected.is_empty() {
        format!("{primary_verb} ({})", selected.len())
    } else {
        primary_verb.to_string()
    };

    let back_btn = show_back.then(|| {
        button("choices-back")
            .ghost()
            .accessibility_label("Previous question")
            .h_7()
            .px_2()
            .rounded(px(6.))
            .text_color(t.text_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(fs_xs()))
                    .child(icon(IconName::CaretLeft, 12.))
                    .child("Back"),
            )
            .on_click(cx.listener(|w, _, _, cx| w.previous_question(cx)))
    });

    let primary_btn = button("choices-submit")
        .primary()
        .accessibility_label(primary_label.clone())
        .disabled(!primary_enabled)
        .h_7()
        .px_3()
        .rounded(px(6.))
        .bg(t.accent)
        .text_color(t.text_on_accent)
        .child(
            div()
                .text_size(px(fs_xs()))
                .font_weight(FontWeight::BOLD)
                .child(primary_label),
        )
        .on_click(cx.listener(|w, _, window, cx| {
            if let Some(prompt) = w.prompt() {
                w.submit_prompt(&prompt, window, cx);
            }
        }));

    let footer = div()
        .px_4()
        .py_3()
        .bg(t.bg_editor.opacity(0.35))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_x_3()
        .gap_y_2()
        .min_w_0()
        .child(
            div()
                .flex_1()
                .min_w(px(100.))
                .truncate()
                .text_size(px(fs_xs()))
                .font_weight(if hint_emphasized {
                    FontWeight::BOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if hint_emphasized {
                    t.text
                } else {
                    t.text_muted
                })
                .child(hint_text),
        )
        .child(
            div()
                .ml_auto()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap_2()
                .max_w_full()
                .children(back_btn)
                .child(primary_btn),
        );

    div().id("choices").mb_2().w_full().min_w_0().child(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded(px(SHEET_RADIUS))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .overflow_hidden()
            .child(header)
            .child(
                div()
                    .id("choices-list")
                    .w_full()
                    .min_w_0()
                    .max_h(px(260.))
                    .overflow_y_scrollbar()
                    .p_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(choice_rows),
            )
            .child(footer),
    )
}
