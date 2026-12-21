use std::fmt::Write as _;

use chrono::{DateTime, Local};
use quilt::overlay::DialogExt as _;
use quilt::button::ButtonVariants as _;
use quilt::overlay::Dialog;
use quilt::ScrollableElement as _;
use gpui::{ClipboardItem, FontWeight, SharedString, WeakEntity, Window, div, prelude::*, px};
use patchwork_domain::chats::{CheckStatus, Message, Role};
use patchwork_ui::text::display_title;
use patchwork_ui::{font_mono, fs_sm, fs_xs, radius, theme};

use crate::window::Workspace;

struct ReplayEntry {
    row: usize,
    time: String,
    is_user: bool,
    headline: String,
    details: Vec<String>,
    files: Vec<String>,
}

fn format_time(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(DateTime::from_timestamp_millis)
        .map_or_else(String::new, |dt| {
            dt.with_timezone(&Local).format("%H:%M").to_string()
        })
}

fn format_duration(start_ms: u64, end_ms: u64) -> Option<String> {
    let elapsed_secs = end_ms.saturating_sub(start_ms) / 1000;
    if elapsed_secs == 0 {
        return None;
    }
    if elapsed_secs < 60 {
        Some(format!("{elapsed_secs}s"))
    } else {
        let mins = elapsed_secs / 60;
        let secs = elapsed_secs % 60;
        Some(format!("{mins}m {secs}s"))
    }
}

fn first_line(text: &str, max_chars: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let mut chars = line.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}

fn summarize_message(row: usize, m: &Message) -> ReplayEntry {
    let time = format_time(m.created_at);
    let is_user = m.role == Role::User;
    if is_user {
        let mut headline = first_line(&m.text, 88);
        if headline.is_empty() && !m.attachments.is_empty() {
            headline = format!("Attached {} item(s)", m.attachments.len());
        } else if headline.is_empty() {
            headline = "Sent message".to_string();
        }
        let mut details = Vec::new();
        if m.steer {
            details.push("Steered active reply".to_string());
        }
        if !m.attachments.is_empty() {
            details.push(format!("{} attachment(s)", m.attachments.len()));
        }
        return ReplayEntry {
            row,
            time,
            is_user,
            headline,
            details,
            files: Vec::new(),
        };
    }

    let mut details = Vec::new();
    if !m.tools.is_empty() {
        let count = m.tools.len();
        details.push(if count == 1 {
            "1 tool call".to_string()
        } else {
            format!("{count} tool calls")
        });
    }
    if !m.files.is_empty() {
        let count = m.files.len();
        details.push(if count == 1 {
            "1 file changed".to_string()
        } else {
            format!("{count} files changed")
        });
    }
    if let Some(checks) = &m.checks {
        let status = match checks.status {
            CheckStatus::Running => "checks running",
            CheckStatus::Passed => "checks passed",
            CheckStatus::Failed => "checks failed",
            CheckStatus::TimedOut => "checks timed out",
            CheckStatus::NotRun => "checks not run",
        };
        details.push(status.to_string());
    }
    if let Some(finished) = m.finished_at
        && let Some(dur) = format_duration(m.created_at, finished)
    {
        details.push(dur);
    }

    let headline = if let Some(err) = &m.error {
        format!("Failed: {}", first_line(err, 72))
    } else if !m.text.trim().is_empty() {
        first_line(&m.text, 88)
    } else if let Some(tool) = m.tools.last() {
        if tool.summary.trim().is_empty() {
            tool.name.clone()
        } else {
            first_line(&tool.summary, 88)
        }
    } else {
        "Agent reply".to_string()
    };

    ReplayEntry {
        row,
        time,
        is_user,
        headline,
        details,
        files: m.files.clone(),
    }
}

fn export_markdown(title: &str, entries: &[ReplayEntry]) -> String {
    let mut out = format!("# Activity timeline: {title}\n\n");
    for entry in entries {
        let who = if entry.is_user { "You" } else { "Agent" };
        let meta = if entry.details.is_empty() {
            String::new()
        } else {
            format!(" ({})", entry.details.join(", "))
        };
        let _ = writeln!(
            out,
            "- {} **{}**: {}{}",
            entry.time, who, entry.headline, meta
        );
        if !entry.files.is_empty() {
            let _ = writeln!(out, "  - Files: {}", entry.files.join(", "));
        }
    }
    out
}

pub(crate) fn open_activity_replay(
    workspace: WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let Some((title, entries)) = workspace
        .read_with(cx, |w, _| {
            let chat = w.chat.as_ref()?;
            let entries: Vec<ReplayEntry> = chat
                .messages
                .iter()
                .filter(|m| !m.queued)
                .enumerate()
                .map(|(row, m)| summarize_message(row, m))
                .collect();
            Some((display_title(&chat.title), entries))
        })
        .ok()
        .flatten()
    else {
        return;
    };

    let markdown = export_markdown(&title, &entries);
    let entries = std::sync::Arc::new(entries);

    window.open_dialog(cx, move |dialog: Dialog, window, cx| {
        let t = *theme(cx);
        let mono = font_mono();
        let entries_list = std::sync::Arc::clone(&entries);
        let markdown_copy = markdown.clone();
        let ws = workspace.clone();
        let list_max_h =
            (f32::from(quilt::window_inner_size(window).height) * 0.55).clamp(140., 420.);

        let rows: Vec<_> = entries_list
            .iter()
            .enumerate()
            .map(|(ix, entry)| {
                let ws = ws.clone();
                let target_row = entry.row;
                let subtitle = entry.details.join(" · ");
                let shown_files: String = if entry.files.len() <= 4 {
                    entry.files.join(", ")
                } else {
                    let head = entry.files[..4].join(", ");
                    format!("{head} (+{} more)", entry.files.len() - 4)
                };
                div()
                    .id(SharedString::from(format!("replay-step-{ix}")))
                    .flex()
                    .items_start()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded(px(radius()))
                    .cursor_pointer()
                    .hover(move |s| s.bg(t.bg_hover))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let _ = ws.update(cx, |w, cx| w.jump_to_row(target_row, window, cx));
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(px(44.))
                            .font_family(mono.clone())
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .pt(px(2.))
                            .child(entry.time.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_size(px(fs_sm()))
                                    .font_weight(if entry.is_user {
                                        FontWeight::BOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(t.text)
                                    .child(entry.headline.clone()),
                            )
                            .when(!subtitle.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_size(px(fs_xs()))
                                        .text_color(t.text_muted)
                                        .child(subtitle),
                                )
                            })
                            .when(!shown_files.is_empty(), |col| {
                                col.child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(px(fs_xs()))
                                        .text_color(t.text_muted)
                                        .child(shown_files),
                                )
                            }),
                    )
            })
            .collect();

        let body = if rows.is_empty() {
            div()
                .py_6()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child("No activity recorded in this conversation yet.")
                .into_any_element()
        } else {
            div()
                .id("activity-replay-scroll")
                .max_h(px(list_max_h))
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap_1()
                .children(rows)
                .into_any_element()
        };

        dialog
            .title(patchwork_ui::dialog_title(format!(
                "Activity timeline: {title}"
            )))
            .w(px(620.))
            .child(body)
            .footer(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        patchwork_ui::button("replay-copy")
                            .ghost()
                            .label("Copy timeline")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    markdown_copy.clone(),
                                ));
                            }),
                    )
                    .child(
                        patchwork_ui::button("replay-close")
                            .primary()
                            .label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}
