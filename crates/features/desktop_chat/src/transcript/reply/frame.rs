//! The top and bottom of a reply: who sent it, and its actions, files and usage.

// Rust guideline compliant 2026-11-27

use crate::prelude::*;
use patchwork_client::AppState;
use patchwork_platform::now_ms;
use super::pieces::is_open;
use super::pieces::action_button;
use gpui::component::clipboard::Clipboard;
use gpui::component::shimmer::ShimmerText;
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{Message, Part, Role as MessageRole, Chat};
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_md, fs_sm, fs_xs, radius, Theme};
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use patchwork_design_text::{format_clock, full_elapsed};
use patchwork_design_icons::icon;
use crate::window::{ReplyNotice};
use patchwork_views_chat::{
    turn_contents::fold_head_of, turn_contents::fold_layout_of, turn_contents::steps_of,
};
use super::{approvals, changed_files, checks, review};
use crate::above_composer::interrupted_reply;

/// What sits under a reply's steps: approvals from before they had a place in the timeline, its
/// files, checks and review, a refusal or error, and its actions.
pub(super) fn foot<W: ChatWindow>(
    w: &W,
    chat: &Chat,
    m: &Message,
    previous: Option<&Message>,
    actions: bool,
    t: &Theme,
    cx: &mut Context<W>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    // Replies saved before approvals had their place in the timeline show them here.
    let loose: Vec<&str> = m
        .approvals
        .iter()
        .filter(|a| {
            !m.parts
                .iter()
                .any(|p| matches!(p, Part::Approval { id } if id == &a.id))
        })
        .map(|a| a.id.as_str())
        .collect();
    if !loose.is_empty() {
        out.push(approvals::approvals(w, m, &loose, t, cx).into_any_element());
    }
    out.extend(changed_files::reply_files(w, m, t, cx).map(IntoElement::into_any_element));
    out.extend(checks::checks_card(w, m, t, cx).map(IntoElement::into_any_element));
    out.extend(review::review_card(w, m, t, cx).map(IntoElement::into_any_element));
    if let Some(refusal) = &m.refusal {
        out.push(
            div()
                .id(SharedString::from(format!("refusal-{}", m.id)))
                .role(Role::Alert)
                .rounded(px(radius()))
                .bg(t.warning_soft)
                .px_3()
                .py_2()
                .text_size(px(fs_sm()))
                .flex()
                .flex_col()
                .gap_1()
                .border_1()
                .border_color(t.warning)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.warning)
                        .child(icon(IconName::ShieldWarning, 15.))
                        .child(match &refusal.category {
                            Some(category) => {
                                format!("Blocked by a safety classifier · {category}")
                            }
                            None => "Blocked by a safety classifier".into(),
                        }),
                )
                .child(div().text_color(t.text).child(refusal.explanation.clone()))
                .into_any_element(),
        );
    }
    if let Some(error) = &m.error {
        out.push(
            div()
                .id(SharedString::from(format!("error-{}", m.id)))
                .role(Role::Alert)
                .rounded(px(radius()))
                .bg(t.danger_soft)
                .px_3()
                .py_2()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(fs_sm()))
                .text_color(t.danger)
                .child(div().flex_1().min_w_0().child(error.clone()))
                // A reply that failed before writing anything has no action row, so its Retry
                // sits with the error.
                .children(
                    previous
                        .filter(|p| {
                            p.role == MessageRole::User
                                && actions
                                && !m.is_streaming()
                                && m.text.trim().is_empty()
                        })
                        .map(|p| {
                            let retry_id = p.id.clone();
                            patchwork_design_theme::button(SharedString::from(format!(
                                "error-retry-{}",
                                m.id
                            )))
                            .label("Retry")
                            .small()
                            .outline()
                            .flex_none()
                            .on_click(cx.listener(
                                move |w, _, _, cx| {
                                    if let Some(p) = w.message(&retry_id) {
                                        let (text, attachments) =
                                            (p.text.clone(), p.attachments.clone());
                                        w.send(text, attachments, None, None, cx);
                                    }
                                },
                            ))
                        }),
                )
                .into_any_element(),
        );
    }
    if let Some(row) = interrupted_reply::resume_row(&w.core, chat, m, t, cx) {
        out.push(row.into_any_element());
    }
    if actions && !m.cut_off && !m.text.trim().is_empty() {
        let streaming = m.is_streaming();
        // The buttons find their message when clicked, so drawing does not copy its text.
        let retry = previous
            .filter(|p| p.role == MessageRole::User)
            .map(|p| p.id.clone());
        let (chat_id, message_id) = (chat.id.clone(), m.id.clone());
        // In a worktree, a second button forks the other way than the setting.
        let other_fork = w.chat_folder().map(|_| {
            let new =
                chat.project_id.is_none() || !AppState::get(cx).settings.worktrees.fork_into_new;
            let label = if new {
                "Fork into a new worktree"
            } else {
                "Fork into the same worktree"
            };
            let (chat_id, message_id) = (chat_id.clone(), message_id.clone());
            action_button(format!("fork-other-{}", m.id), label, IconName::GitFork, t).on_click(
                cx.listener(move |w, _, _, cx| {
                    w.fork(&chat_id, &message_id, Some(new), cx);
                }),
            )
        });
        let copy_id = m.id.clone();
        out.push(
            div()
                .flex()
                .items_center()
                .when(streaming, gpui::Styled::invisible)
                .child({
                    let window = cx.entity().downgrade();
                    Clipboard::new(SharedString::from(format!("copy-{}", m.id)))
                        .label("Copy")
                        .value_fn(move |_, cx| {
                            window
                                .upgrade()
                                .and_then(|w| w.read(cx).message(&copy_id).map(|m| m.text.clone()))
                                .unwrap_or_default()
                                .into()
                        })
                })
                .children(retry.map(|retry_id| {
                    action_button(
                        format!("retry-{}", m.id),
                        "Retry",
                        IconName::ArrowClockwise,
                        t,
                    )
                    .on_click(cx.listener(move |w, _, _, cx| {
                        if let Some(p) = w.message(&retry_id) {
                            let (text, attachments) = (p.text.clone(), p.attachments.clone());
                            w.send(text, attachments, None, None, cx);
                        }
                    }))
                }))
                .child(
                    action_button(format!("fork-{}", m.id), "Fork", IconName::GitFork, t).on_click(
                        cx.listener(move |w, _, _, cx| w.fork(&chat_id, &message_id, None, cx)),
                    ),
                )
                .children(other_fork)
                .child(
                    div()
                        .ml_1p5()
                        .h_6()
                        .flex()
                        .items_center()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(format_clock(m.created_at)),
                )
                .into_any_element(),
        );
    }
    out
}

/// What a running reply's head line says after "Working for 12s".
fn notice_text(notice: &ReplyNotice) -> String {
    match notice {
        ReplyNotice::Retrying(reason, Some(attempt), Some(max)) => {
            format!("· Retrying, {reason} ({attempt}/{max})")
        }
        ReplyNotice::Retrying(reason, _, _) => format!("· Retrying, {reason}"),
        ReplyNotice::Quiet(since) => format!(
            "· No output for {}",
            full_elapsed(now_ms().saturating_sub(*since))
        ),
    }
}

/// The reply's head line: "Working for 12s" while it streams, else its fold.
pub(super) fn head<W: ChatWindow>(w: &W, m: &Message, t: &Theme, cx: &mut Context<W>) -> Div {
    let streaming = m.is_streaming();
    let steps = steps_of(m, w.shows_notes(cx));
    let layout = fold_layout_of(m, &steps, streaming);
    let open = is_open(w, m);
    let head_box = |row: AnyElement| {
        div()
            .mb_1p5()
            .border_b_1()
            .border_color(t.border)
            .pt_1()
            .pb_2()
            .child(row)
    };
    if streaming {
        head_box(
            div()
                .id(SharedString::from(format!("status-{}", m.id)))
                .role(Role::Status)
                .h_6()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_md()))
                .text_color(t.text_muted)
                // A fixed id keeps the sweep going as the seconds tick over.
                .child(
                    ShimmerText::new(format!(
                        "Working for {}",
                        full_elapsed(now_ms().saturating_sub(m.created_at))
                    ))
                    .id(SharedString::from(format!("working-{}", m.id))),
                )
                .children(
                    w.notices.get(&m.id).map(|(_, notice)| {
                        div().text_color(t.text_subtle).child(notice_text(notice))
                    }),
                )
                .into_any_element(),
        )
    } else {
        let head = fold_head_of(m, layout.actions, open);
        let id = m.id.clone();
        head_box(
            patchwork_design_theme::button(SharedString::from(format!("fold-{}", m.id)))
                .text()
                .accessibility_label(head.label.clone())
                .aria_expanded(open)
                .h_6()
                .text_color(t.text_muted)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(fs_md()))
                        .child(head.label)
                        .children(
                            head.action
                                .map(|a| div().text_color(t.text_subtle).child(a)),
                        )
                        .when(layout.actions > 0, |b| {
                            b.child(icon(
                                if open {
                                    IconName::CaretDown
                                } else {
                                    IconName::CaretRight
                                },
                                13.,
                            ))
                        }),
                )
                .on_click(cx.listener(move |w, _, _, cx| {
                    if !w.transcript.open_folds.remove(&id) {
                        w.transcript.open_folds.insert(id.clone());
                    }
                    cx.notify();
                }))
                .into_any_element(),
        )
    }
}
