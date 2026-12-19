use std::collections::{BTreeMap};
use gpui::{App};
use loom_core::{Element};
use patchwork_client::{PendingApproval, Session};
use patchwork_ui::{fs_lg, fs_sm, fs_xs, radius_lg, theme};
use patchwork_protocol::messages::{ApprovalState, Question};
use crate::shell::{Shell};
use crate::ui::{markdown, Ui as _, col, text};

use super::blocks::{show_all};
use super::text::{single_line};
use super::{TOOL_OUTPUT_LINES, TOOL_OUTPUT_MAX};

#[derive(Clone, Copy)]
pub(super) struct ApprovalView<'a> {
    pub(super) id: &'a str,
    pub(super) title: &'a str,
    pub(super) detail: &'a str,
    pub(super) questions: &'a [Question],
    pub(super) recorded_answers: &'a BTreeMap<String, Vec<String>>,
    pub(super) state: ApprovalState,
    pub(super) secret: bool,
}

pub(super) fn approval(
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
                            .with_child(markdown::inline(
                                &q.question,
                                fs_sm(),
                                t.text,
                                true,
                                true,
                                cx,
                            ))
                            .with_child(markdown::inline(
                                &answer,
                                fs_sm(),
                                t.text_muted,
                                false,
                                true,
                                cx,
                            )),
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
        return panel(crate::screens::approvals::secret_notice(title, cx), cx);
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
        return panel(
            crate::screens::approvals::questionnaire(shell, &pending, interactive, cx),
            cx,
        );
    }
    pending_card(
        shell,
        "Waiting for approval",
        title,
        detail,
        &format!("{message_id}:{id}"),
        waiting.map(|waiting| crate::screens::approvals::answers(waiting, cx)),
        cx,
    )
}

pub(super) fn panel(child: Element, cx: &App) -> Element {
    let t = theme(cx);
    col()
        .bg(t.bg_panel)
        .radius(radius_lg())
        .pad(12.0)
        .with_child(child)
}

pub(super) fn pending_card(
    shell: &Shell,
    heading: &str,
    title: &str,
    detail: &str,
    key: &str,
    answers: Option<Element>,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let mut card = col()
        .bg(t.bg_panel)
        .radius(radius_lg())
        .pad(12.0)
        .gap(8.0)
        .with_child(text(heading.to_string()).size(fs_sm()).bold().fg(t.warning))
        .with_child(markdown::inline(title, fs_lg(), t.text, false, true, cx));
    let detail = detail.trim();
    if !detail.is_empty() {
        let full_key = format!("{key}:detail");
        let full_open = shell.screens.chat.open.contains(&full_key);
        let truncated = detail.len() > TOOL_OUTPUT_MAX
            || detail.lines().count() > usize::try_from(TOOL_OUTPUT_LINES).unwrap_or(usize::MAX);
        let mut words = text(detail.to_string())
            .prop("font_family", "mono")
            .prop("selectable", true)
            .size(fs_xs())
            .fg(t.text_muted);
        if truncated && !full_open {
            words = words.lines(TOOL_OUTPUT_LINES);
        }
        card = card.with_child(words);
        if truncated {
            card = card.with_child(show_all(full_key, full_open, cx));
        }
    }
    if let Some(answers) = answers {
        card = card.with_child(answers);
    }
    card
}
