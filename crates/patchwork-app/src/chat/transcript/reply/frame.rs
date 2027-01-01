//! The top and bottom of a reply: who sent it, and its actions, files and usage.

use crate::window::Workspace;
use patchwork_client::AppState;
use patchwork_services::platform::now_ms;
use super::pieces::is_open;
use super::pieces::action_button;
use quilt::Icon;
use quilt::Alert;
use quilt::button::Button;
use patchwork_ui::Clipboard;
use quilt::ShimmerText;
use gpui::{AnyElement, Div, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{Message, Part, Role as MessageRole, Chat};
use patchwork_ui::icons::IconName;
use patchwork_ui::{Theme, fs_md, fs_sm, fs_xs};
use quilt::Sizable as _;
use quilt::button::ButtonVariants as _;
use patchwork_ui::text::{format_clock, full_elapsed};
use patchwork_ui::icons::icon;
use crate::chat::window::{ReplyNotice};
use patchwork_ui::chat::{
    turn_contents::FoldSummary, turn_contents::StepPlan, turn_contents::fold_head_of,
    turn_contents::local_url,
};
use super::{approvals, changed_files, checks, review};
use crate::chat::above_composer::interrupted_reply;

/// What sits under a reply's steps: approvals from before they had a place in the timeline, its
/// files, checks and review, a refusal or error, and its actions.
pub(super) fn foot(
    w: &Workspace,
    chat: &Chat,
    m: &Message,
    previous: Option<&Message>,
    actions: bool,
    t: &Theme,
    cx: &mut Context<Workspace>,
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
            refusal_alert(&m.id, refusal.category.as_deref(), &refusal.explanation, t)
                .into_any_element(),
        );
    }
    let resumable = chat
        .resumable_reply()
        .is_some_and(|last| last.id == m.id && !chat.is_replying());
    let has_text = !m.text.trim().is_empty();
    let has_body = has_text || !m.parts.is_empty() || !m.tools.is_empty() || !m.files.is_empty();
    let row_actions = actions && !m.cut_off && has_body;
    let mut row_retry = None;
    let mut recovery = None;
    if let Some(error) = &m.error {
        // A reply that failed before writing anything has no action row, so its Retry sits under
        // the error, in the resume row when the reply has one.
        let retry = previous
            .filter(|p| p.role == MessageRole::User && actions && !m.is_streaming() && !has_body)
            .map(|p| {
                let retry_id = p.id.clone();
                retry_button(&m.id).on_click(cx.listener(move |w, _, _, cx| {
                    if let Some(p) = w.message(&retry_id) {
                        let (text, attachments) = (p.text.clone(), p.attachments.clone());
                        w.send(text, attachments, None, None, cx);
                    }
                }))
            });
        let (alert, recover) = error_callout(&m.id, error, t, cx);
        out.push(alert.into_any_element());
        recovery = recover;
        if resumable {
            row_retry = retry;
        } else if !row_actions {
            // Nothing else takes these buttons, so they sit in one row under the alert.
            let mut fallback: Vec<AnyElement> = Vec::new();
            if let Some(retry) = retry {
                fallback.push(retry.into_any_element());
            }
            if let Some(recover) = recovery.take() {
                fallback.push(recover.into_any_element());
            }
            if !fallback.is_empty() {
                out.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .children(fallback)
                        .into_any_element(),
                );
            }
        }
    }
    if let Some(row) = interrupted_reply::resume_row(
        &w.core,
        &w.composer,
        chat,
        m,
        interrupted_reply::ResumeButtons {
            retry: row_retry,
            recovery: recovery.take(),
        },
        t,
        cx,
    ) {
        out.push(row.into_any_element());
    }
    if row_actions {
        let streaming = m.is_streaming();
        // The buttons find their message when clicked, so drawing does not copy its text.
        let retry = previous
            .filter(|p| p.role == MessageRole::User)
            .map(|p| p.id.clone());
        let (chat_id, message_id) = (chat.id.clone(), m.id.clone());
        let clock = match w.core.room_author(chat, &m.id) {
            Some(author) => format!("{author} · {}", format_clock(m.created_at)),
            None => format_clock(m.created_at),
        };
        // In a worktree, a second button forks the other way than the setting.
        let other_fork = w.chat_folder().map(|_| {
            let settings = &AppState::get(cx).settings;
            let new = chat
                .project_id
                .as_deref()
                .is_none_or(|id| !settings.uses_worktree(id) || !settings.worktrees.fork_into_new);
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
        #[cfg(not(feature = "voice"))]
        let read_button: Option<AnyElement> = None;
        #[cfg(feature = "voice")]
        let read_button = {
            let reading = w.composer.read(cx).reading_message_id() == Some(m.id.as_str());
            let voice_on = patchwork_client::AppState::get(cx).settings.voice.enabled;
            (has_text && (voice_on || reading)).then(|| {
                let read_id = m.id.clone();
                let read_label = if reading {
                    "Stop reading"
                } else {
                    "Read aloud"
                };
                patchwork_ui::button(SharedString::from(format!("read-{}", m.id)))
                    .ghost()
                    .small()
                    .accessibility_label(read_label)
                    .h_6()
                    .px_1p5()
                    .rounded(px(patchwork_ui::radius_sm()))
                    .text_color(if reading { t.accent } else { t.text_muted })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(fs_xs()))
                            .child(
                                quilt::Icon::from(if reading {
                                    IconName::SpeakerSlash
                                } else {
                                    IconName::SpeakerHigh
                                })
                                .size(px(13.)),
                            )
                            .child(read_label),
                    )
                    .on_click(cx.listener(move |w, _, window, cx| {
                        if let Some(text) = w.message(&read_id).map(|m| m.text.clone()) {
                            let id = read_id.clone();
                            let composer = w.composer.clone();
                            window.defer(cx, move |window, cx| {
                                composer.update(cx, |c, cx| {
                                    c.toggle_read_message(id, text, window, cx);
                                });
                            });
                        }
                    }))
            })
        };
        out.push(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_y_1()
                .min_w_0()
                .when(streaming, gpui::Styled::invisible)
                .when(has_text, |row| {
                    let window = cx.entity().downgrade();
                    row.child(
                        Clipboard::new(SharedString::from(format!("copy-{}", m.id)))
                            .label("Copy")
                            .value_fn(move |_, cx| {
                                let text = window
                                    .upgrade()
                                    .and_then(|w| {
                                        w.read(cx).message(&copy_id).map(|m| m.text.clone())
                                    })
                                    .unwrap_or_default();
                                if AppState::get(cx).settings.copy_as_plain_text {
                                    patchwork_ui::text::markdown::plain_text(&text)
                                } else {
                                    text
                                }
                                .into()
                            }),
                    )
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
                .children(read_button)
                .children(recovery.take())
                .child(
                    div()
                        .ml_1p5()
                        .h_6()
                        .flex()
                        .items_center()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(clock),
                )
                .into_any_element(),
        );
    }
    out
}

/// The first line of a refusal's callout, with the policy area when the agent named one.
fn refusal_title(category: Option<&str>) -> String {
    match category {
        Some(category) => format!("Blocked by a safety classifier · {category}"),
        None => "Blocked by a safety classifier".to_owned(),
    }
}

/// The callout under a reply a safety classifier stopped: what stopped it, then why.
fn refusal_alert(id: &str, category: Option<&str>, explanation: &str, t: &Theme) -> Alert {
    let title = refusal_title(category);
    Alert::warning(
        SharedString::from(format!("refusal-{id}")),
        explanation.to_owned(),
    )
    .icon(Icon::from(IconName::ShieldWarning).text_color(t.warning))
    .title(title)
    .small()
    .bg(t.warning_soft)
    .border_color(t.warning)
    .text_color(t.text)
    .text_size(px(fs_sm()))
}

/// The Retry button of the error callout under reply `id`, before it is told what to send again.
fn retry_button(id: &str) -> Button {
    patchwork_ui::action_button(SharedString::from(format!("error-retry-{id}")))
        .accessibility_label("Send the message again")
        .child("Retry")
}

#[derive(Clone, Copy)]
enum ErrorCategory {
    Auth,
    Network,
    Limit,
    Context,
    Other,
}

fn classify_error(error: &str) -> ErrorCategory {
    let lower = error.to_lowercase();
    if [
        "401",
        "unauthorized",
        "invalid api key",
        "api key",
        "expired token",
        "not logged in",
        "sign in",
        "login required",
        "authentication",
        "forbidden",
        "403",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        ErrorCategory::Auth
    } else if [
        "429",
        "rate limit",
        "too many requests",
        "quota",
        "usage limit",
        "billing",
        "credit",
        "overloaded",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        ErrorCategory::Limit
    } else if [
        "context length",
        "maximum context",
        "too many tokens",
        "prompt is too long",
        "token limit",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        ErrorCategory::Context
    } else if [
        "connection refused",
        "dns",
        "timed out",
        "timeout",
        "network",
        "unreachable",
        "broken pipe",
        "reset by peer",
        "econnreset",
        "tls",
        "handshake",
        "offline",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        ErrorCategory::Network
    } else {
        ErrorCategory::Other
    }
}

fn error_callout(
    id: &str,
    error: &str,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> (Div, Option<Button>) {
    let category = classify_error(error);
    let mut alert = Alert::error(SharedString::from(format!("error-{id}")), error.to_owned())
        .icon(Icon::from(IconName::Warning).text_color(t.danger))
        .small()
        .bg(t.danger_soft)
        .border_color(t.danger)
        .text_color(t.danger)
        .text_size(px(fs_sm()));
    let title = match category {
        ErrorCategory::Auth => Some("Authentication required"),
        ErrorCategory::Network => Some("Connection interrupted"),
        ErrorCategory::Limit => Some("Provider limit reached"),
        ErrorCategory::Context => Some("Context limit exceeded"),
        ErrorCategory::Other => None,
    };
    if let Some(title) = title {
        alert = alert.title(title);
    }
    let recovery = match category {
        ErrorCategory::Auth => Some(
            patchwork_ui::action_button(SharedString::from(format!("error-auth-{id}")))
                .accessibility_label("Open provider settings")
                .child("Provider settings")
                .on_click(cx.listener(|w, _, window, cx| {
                    w.open_settings(Some("providers"), window, cx);
                })),
        ),
        ErrorCategory::Limit => Some(
            patchwork_ui::action_button(SharedString::from(format!("error-usage-{id}")))
                .accessibility_label("Open usage settings")
                .child("Check usage")
                .on_click(cx.listener(|w, _, window, cx| {
                    w.open_settings(Some("usage"), window, cx);
                })),
        ),
        ErrorCategory::Network | ErrorCategory::Context | ErrorCategory::Other => None,
    };
    (div().w_full().child(alert), recovery)
}

/// The button that folds and unfolds the steps of reply `id`: what the turn did, then what
/// pressing it does, then a caret when there are steps to show.
///
/// It is the trigger of the reply's [`Collapsible`], and takes its click from the caller.
fn fold_trigger(id: &str, head: FoldSummary, actions: usize, open: bool, t: &Theme) -> Button {
    patchwork_ui::button(SharedString::from(format!("fold-{id}")))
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
                        .map(|a| div().text_color(t.text_subtle).child(format!("· {a}"))),
                )
                .when(actions > 0, |b| {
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

fn current_activity(m: &Message) -> Option<String> {
    use patchwork_client::local::core::chats::ApprovalStatus;
    use patchwork_ui::chat::turn_contents::{is_running, tool_label};
    if let Some(approval) = m
        .approvals
        .iter()
        .rfind(|a| a.status == ApprovalStatus::Pending)
    {
        let waiting = if approval.questions.is_empty() {
            "Waiting for your approval"
        } else {
            "Waiting for your answer"
        };
        return Some(format!("· {waiting}"));
    }
    m.tools
        .iter()
        .rfind(|tool| is_running(tool))
        .map(|tool| format!("· {}", tool_label(tool)))
}

/// The reply's head line: "Working for 12s" while it streams, else its fold.
pub(super) fn head(w: &Workspace, m: &Message, t: &Theme, cx: &mut Context<Workspace>) -> Div {
    let head_box = |row: AnyElement, preview: Option<AnyElement>| {
        div()
            // A row, so the fold's button takes its words' width and starts where "Working for"
            // did, not stretched across with its words in the middle.
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .min_w_0()
            .mb_1p5()
            .border_b_1()
            .border_color(t.border)
            .pt_1()
            .pb_2()
            .child(row)
            .children(preview.map(|link| div().flex_1().min_w_0().flex().justify_end().child(link)))
    };
    if m.is_streaming() {
        let author = w
            .chat
            .as_ref()
            .and_then(|chat| w.core.room_author(chat, &m.id));
        return head_box(
            div()
                .id(SharedString::from(format!("status-{}", m.id)))
                .role(Role::Status)
                .min_h_6()
                .min_w_0()
                .max_w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_md()))
                .text_color(t.text_muted)
                // A fixed id keeps the sweep going as the seconds tick over.
                .child(
                    ShimmerText::new(format!(
                        "{}Working for {}",
                        author.map_or_else(String::new, |author| format!("{author} · ")),
                        full_elapsed(now_ms().saturating_sub(m.created_at))
                    ))
                    .id(SharedString::from(format!("working-{}", m.id)))
                    .on_overlay(),
                )
                .children(
                    w.notices
                        .get(&m.id)
                        .map(|(_, notice)| notice_text(notice))
                        .or_else(|| current_activity(m))
                        .map(|text| {
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(t.text_subtle)
                                .child(text)
                        }),
                )
                .into_any_element(),
            None,
        );
    }
    let compact = AppState::get(cx).settings.compact_tools;
    let open = is_open(w, m, compact);
    let (actions, preview) = if !open || m.cut_off {
        let notes = w.step_view(cx);
        let plan = crate::chat::transcript::message_list::plan_for(w, m, notes);
        let actions = if m.cut_off {
            plan.and_then(|plan| plan.fold_layout(m, false))
                .or_else(|| StepPlan::after(None, m, notes).fold_layout(m, false))
                .map_or(0, |layout| layout.actions)
        } else {
            0
        };
        // A dev server a shell command started, offered on the head line while the steps that
        // show it are folded away.
        let preview = (!open)
            .then(|| match plan {
                Some(plan) => plan.last_url(m),
                None => m.tools.iter().rev().find_map(|tool| local_url(tool)),
            })
            .flatten()
            .map(|url| super::steps::preview_link(&m.id, url, t, cx).into_any_element());
        (actions, preview)
    } else {
        (0, None)
    };
    let head = fold_head_of(m, actions, open);
    let id = m.id.clone();
    let trigger =
        fold_trigger(&m.id, head, actions, open, t).on_click(cx.listener(move |w, _, _, cx| {
            if !w.transcript.open_folds.remove(&id) {
                w.transcript.open_folds.insert(id.clone());
            }
            cx.notify();
        }));
    // The steps the fold shows are rows of the transcript's list, cut again when the fold
    // opens or closes, so the head holds the trigger and the list holds its content.
    head_box(trigger.into_any_element(), preview)
}
