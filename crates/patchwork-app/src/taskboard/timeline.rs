use chrono::{DateTime, Datelike as _, Local, TimeZone as _};
use quilt::ScrollableElement as _;
use gpui::{AnyElement, App, Role, SharedString, div, prelude::*, px};
use patchwork_client::AppState;
use patchwork_client::local::core::board::{PERSON, Status};
use patchwork_ui::text::display_title;
use patchwork_ui::{fs_sm, fs_xs, radius_lg};

use super::layout::{glass, ink};
use super::requests::Orchestrator;
use super::tickets::{column_dot, status_name};

const TIMELINE_W: f32 = 760.;
const EXCERPT: usize = 240;

struct Entry {
    at: u64,
    id: String,
    title: String,
    status: Status,
    action: String,
    text: String,
}

fn local(at: u64) -> Option<DateTime<Local>> {
    i64::try_from(at)
        .ok()
        .and_then(|ms| Local.timestamp_millis_opt(ms).single())
}

fn day_label(at: u64) -> String {
    let Some(when) = local(at) else {
        return String::new();
    };
    let today = Local::now().date_naive();
    let day = when.date_naive();
    match (today - day).num_days() {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if day.year() == today.year() => day.format("%A, %B %-d").to_string(),
        _ => day.format("%B %-d, %Y").to_string(),
    }
}

fn clock(at: u64) -> String {
    local(at).map_or_else(String::new, |when| when.format("%-I:%M %p").to_string())
}

fn excerpt(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(EXCERPT) {
        Some((cut, _)) => format!("{}…", text[..cut].trim_end()),
        None => text.to_string(),
    }
}

impl Orchestrator {
    fn timeline_entries(&self, cx: &App) -> Vec<Entry> {
        let chats = &AppState::get(cx).chats;
        let who = |author: &str| {
            if author == PERSON {
                "You".to_string()
            } else {
                chats
                    .iter()
                    .find(|chat| chat.id == author)
                    .map_or_else(|| author.to_string(), |chat| display_title(&chat.title))
            }
        };
        let mut entries = Vec::new();
        for task in &self.tickets {
            let entry = |at: u64, action: String, text: String| Entry {
                at,
                id: task.id.clone(),
                title: task.title.clone(),
                status: task.status,
                action,
                text,
            };
            entries.push(entry(task.created_at, "Created".into(), String::new()));
            if task.updated_at > task.created_at {
                entries.push(entry(
                    task.updated_at,
                    format!("Updated in {}", status_name(task.status)),
                    String::new(),
                ));
            }
            for comment in &task.comments {
                entries.push(entry(
                    comment.at,
                    format!("{} commented", who(&comment.author)),
                    excerpt(&comment.text),
                ));
            }
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.at));
        entries
    }

    pub(super) fn timeline(&self, cx: &mut Context<Self>) -> AnyElement {
        let entries = self.timeline_entries(cx);
        let mut list = div()
            .id("board-timeline-list")
            .role(Role::List)
            .aria_label("Timeline")
            .w_full()
            .max_w(px(TIMELINE_W))
            .flex()
            .flex_col()
            .pb_6();
        if entries.is_empty() {
            list = list.child(
                div()
                    .pt_6()
                    .text_size(px(fs_sm()))
                    .text_color(ink(0.6))
                    .child("Nothing has happened on this board yet."),
            );
        }
        let mut last_day = String::new();
        for (ix, entry) in entries.into_iter().enumerate() {
            let day = day_label(entry.at);
            if day != last_day {
                list = list.child(
                    div()
                        .pt_5()
                        .pb_2()
                        .px_3()
                        .text_size(px(fs_sm()))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(ink(0.6))
                        .child(day.clone()),
                );
                last_day = day;
            }
            let id = entry.id.clone();
            let text = entry.text;
            list = list.child(
                div()
                    .id(SharedString::from(format!("timeline-{ix}")))
                    .role(Role::ListItem)
                    .aria_label(format!("{}, {}", entry.title, entry.action))
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .rounded(px(radius_lg()))
                    .cursor_pointer()
                    .hover(|s| s.bg(glass(0.85)))
                    .child(
                        div()
                            .flex_none()
                            .mt(px(6.))
                            .size(px(8.))
                            .rounded_full()
                            .bg(column_dot(entry.status, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_baseline()
                                    .gap_x_2()
                                    .gap_y_0p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(entry.title),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(fs_sm()))
                                            .text_color(ink(0.6))
                                            .child(entry.action),
                                    ),
                            )
                            .when(!text.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_size(px(fs_sm()))
                                        .text_color(ink(0.75))
                                        .child(text),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(fs_xs()))
                            .text_color(ink(0.6))
                            .child(clock(entry.at)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_ticket(Some(&id), window, cx);
                    })),
            );
        }
        div()
            .id("board-timeline")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .items_center()
            .child(list)
            .into_any_element()
    }
}
