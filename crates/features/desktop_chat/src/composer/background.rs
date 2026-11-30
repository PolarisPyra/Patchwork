//! The footer's chip for the tasks an agent left running, and the popover that lists them.
//!
//! The chip says how many run and how long the oldest has, or how many Patchwork closing ended.
//! It sits in the footer's row, so a task starting or ending never moves the draft or the
//! transcript. The popover lists each running task with Stop, then the ended ones with Run again
//! and one Dismiss all.

// Rust guideline compliant 2026-10-09

use std::time::Duration;

use gpui::component::Icon;
use gpui::component::Sizable as _;
use gpui::component::button::ButtonVariants as _;
use gpui::component::popover::Popover;
use gpui::component::scroll::ScrollableElement as _;
use gpui::{Anchor, AnyElement, Div, FontWeight, Role, SharedString, div, prelude::*, px, relative};
use patchwork_client::local::core::chats::{BackgroundTask, Chat, TaskStatus};
use patchwork_design_icons::{IconName, Spinner, icon};
use patchwork_design_theme::{Theme, fs_sm, fs_xs, radius};
use patchwork_platform::now_ms;

use super::chips::trigger;
use super::draft::Composer;
use crate::host::ChatEvent;
use crate::transcript::reply::background_tasks::{elapsed, kind_label};

/// The popover's width.
const POPOVER_W: f32 = 420.;
/// The popover's greatest height; more tasks than fit scroll inside it.
const POPOVER_MAX_H: f32 = 360.;
/// The space between the chip and the popover above it.
const GAP: f32 = 8.;

/// The tasks chip's own state, kept on the composer.
#[derive(Debug, Default)]
pub(crate) struct ChipState {
    /// The popover is open.
    open: bool,
    /// A redraw is due within the second, for the elapsed time the chip shows.
    ticking: bool,
}

/// A chat's background tasks, split as the chip counts them.
#[derive(Debug, Default)]
pub(super) struct Tasks {
    /// Tasks still running or waiting, oldest first.
    pub live: Vec<BackgroundTask>,
    /// Tasks that Patchwork closing ended, which the user has not run again or dismissed.
    pub stopped: Vec<BackgroundTask>,
}

impl Tasks {
    /// The open chat's tasks, leaving out those in `hidden`, which another card lists.
    pub(super) fn of(chat: &Chat, hidden: &[String]) -> Self {
        let all = chat.messages.iter().flat_map(|m| &m.background);
        let mut live: Vec<BackgroundTask> = all
            .clone()
            .filter(|task| task.status.is_live() && !hidden.contains(&task.tool_id))
            .cloned()
            .collect();
        live.sort_by_key(|task| task.started_at);
        let stopped = all.filter(|task| task.cut_off).cloned().collect();
        Self { live, stopped }
    }

    /// Whether there is nothing to show, so the chip is left out.
    pub(super) fn is_empty(&self) -> bool {
        self.live.is_empty() && self.stopped.is_empty()
    }
}

/// What the chip says: how many run and for how long the oldest has, else how many ended.
fn chip_label(live: usize, stopped: usize, oldest_ms: Option<u64>) -> String {
    if live > 0 {
        let count = format!("{live} running");
        oldest_ms.map_or(count.clone(), |ms| format!("{count} · {}", elapsed(ms)))
    } else {
        format!("{stopped} stopped")
    }
}

/// What a screen reader hears for the chip.
fn chip_aria(live: usize, stopped: usize) -> String {
    match (live, stopped) {
        (0, n) => format!("{n} background tasks stopped when Patchwork closed"),
        (n, 0) => format!("{n} background tasks running"),
        (n, m) => format!("{n} background tasks running, {m} stopped when Patchwork closed"),
    }
}

impl Composer {
    /// The chip for the chat's background tasks, with their popover; none while there are none.
    pub(super) fn tasks_chip(
        &mut self,
        tasks: &Tasks,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if tasks.is_empty() {
            self.tasks.open = false;
            return None;
        }
        let now = now_ms();
        if !tasks.live.is_empty() {
            self.tick_each_second(cx);
        }
        let oldest = tasks
            .live
            .first()
            .map(|task| now.saturating_sub(task.started_at));
        let (live, stopped) = (tasks.live.len(), tasks.stopped.len());
        let lead = if live > 0 {
            Spinner::new()
                .with_size(px(12.))
                .color(t.text_muted)
                .into_any_element()
        } else {
            icon(IconName::Warning, 14.)
                .text_color(t.text_muted)
                .into_any_element()
        };
        let open = self.tasks.open;
        let button = trigger(
            "background-tasks",
            chip_aria(live, stopped),
            div()
                .child(div().flex_none().child(lead))
                .child(div().flex_none().child(chip_label(live, stopped, oldest)))
                .child(
                    icon(
                        if open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretUp
                        },
                        12.,
                    )
                    .flex_none()
                    .text_color(t.text_muted),
                ),
            t,
            cx,
        )
        .text_color(if open { t.text } else { t.text_muted });
        let body = open.then(|| self.tasks_body(tasks, now, t, cx));
        let composer = cx.entity().downgrade();
        Some(
            Popover::new("background-tasks-popover")
                .anchor(Anchor::BottomRight)
                .offset(px(GAP))
                .open(open)
                .on_open_change(move |&open, _, cx| {
                    _ = composer.update(cx, |c, cx| {
                        c.tasks.open = open;
                        cx.notify();
                    });
                })
                .trigger(button)
                .w(px(POPOVER_W))
                .p_0()
                .overflow_hidden()
                .text_color(t.text)
                .children(body)
                .into_any_element(),
        )
    }

    /// Draws the composer again in a second, for the elapsed times the chip shows.
    fn tick_each_second(&mut self, cx: &mut Context<Self>) {
        if self.tasks.ticking {
            return;
        }
        self.tasks.ticking = true;
        patchwork_design_tasks::after(cx, Duration::from_secs(1), |this, cx| {
            this.tasks.ticking = false;
            cx.notify();
        });
    }

    /// The popover's list: the running tasks, then the ended ones under their own heading.
    fn tasks_body(
        &self,
        tasks: &Tasks,
        now: u64,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let live: Vec<Div> = tasks
            .live
            .iter()
            .enumerate()
            .map(|(i, task)| live_row(i, task, now, t, cx))
            .collect();
        let stopped = (!tasks.stopped.is_empty()).then(|| {
            let rows: Vec<Div> = tasks
                .stopped
                .iter()
                .enumerate()
                .map(|(i, task)| stopped_row(i, task, t, cx))
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_1()
                .when(!tasks.live.is_empty(), |d| {
                    d.mt_1().pt_2().border_t_1().border_color(t.border)
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(fs_xs()))
                                .text_color(t.text_muted)
                                .child("Stopped when Patchwork closed"),
                        )
                        .child(
                            patchwork_design_theme::button("dismiss-stopped")
                                .ghost()
                                .xsmall()
                                .label("Dismiss all")
                                .text_color(t.text_muted)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.emit(ChatEvent::DismissStopped);
                                })),
                        ),
                )
                .children(rows)
        });
        div()
            .id("background-tasks-list")
            .role(Role::Region)
            .aria_label("Background tasks")
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .max_h(px(POPOVER_MAX_H))
            .overflow_y_scrollbar()
            .text_size(px(fs_sm()))
            // The elapsed times change in place; equal-width digits keep them still.
            .font_features(patchwork_design_theme::tabular_figures())
            .children(live)
            .children(stopped)
    }
}

/// The start of a row: the task's kind, and what it does, cut short to fit.
fn task_row(task: &BackgroundTask, t: &Theme) -> Div {
    div()
        .flex()
        .min_w_0()
        .min_h(px(28.))
        .items_center()
        .gap_2()
        .px_1()
        .rounded(px(radius()))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text)
                .child(kind_label(&task.kind).to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(t.text_muted)
                .child(task.description.clone()),
        )
}

/// A running task: its kind, what it does, its latest progress, how long it has run, and Stop
/// when the agent gave it an id.
fn live_row(
    i: usize,
    task: &BackgroundTask,
    now: u64,
    t: &Theme,
    cx: &mut Context<Composer>,
) -> Div {
    let state = if task.status == TaskStatus::Running {
        elapsed(now.saturating_sub(task.started_at))
    } else {
        "Waiting".to_string()
    };
    let stop = task.task_id.clone().map(|task_id| {
        patchwork_design_theme::button(SharedString::from(format!("stop-task-{i}")))
            .ghost()
            .small()
            // The button's own icon slot draws it at 12 px; a child keeps it at a readable 16.
            .child(
                Icon::from(IconName::StopCircle)
                    .size(px(16.))
                    .text_color(t.danger),
            )
            .accessibility_label(format!("Stop {}", task.description))
            .tooltip("Stop")
            .flex_none()
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ChatEvent::StopTask(task_id.clone()));
            }))
    });
    task_row(task, t)
        .children(task.summary.clone().map(|summary| {
            div()
                .flex_none()
                .min_w_0()
                .max_w(relative(0.35))
                .truncate()
                .text_color(t.text_subtle)
                .child(summary)
        }))
        .child(div().flex_none().text_color(t.text_muted).child(state))
        .children(stop)
}

/// A task Patchwork closing ended: its kind, what it did, and Run again.
fn stopped_row(i: usize, task: &BackgroundTask, t: &Theme, cx: &mut Context<Composer>) -> Div {
    let tool_id = task.tool_id.clone();
    task_row(task, t).child(
        patchwork_design_theme::button(SharedString::from(format!("run-again-{i}")))
            .ghost()
            .xsmall()
            .label("Run again")
            .accessibility_label(format!("Run {} again", task.description))
            .flex_none()
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(ChatEvent::RunAgain(tool_id.clone()));
            })),
    )
}

#[cfg(test)]
mod tests {
    use super::{chip_aria, chip_label};

    #[test]
    fn the_chip_counts_running_tasks_and_times_the_oldest() {
        assert_eq!(chip_label(3, 0, Some(724_000)), "3 running · 12:04");
        assert_eq!(chip_label(1, 2, None), "1 running");
    }

    #[test]
    fn with_nothing_running_the_chip_counts_the_stopped_tasks() {
        assert_eq!(chip_label(0, 2, None), "2 stopped");
        assert_eq!(
            chip_aria(0, 2),
            "2 background tasks stopped when Patchwork closed"
        );
    }

    #[test]
    fn a_screen_reader_hears_both_counts() {
        assert_eq!(
            chip_aria(1, 1),
            "1 background tasks running, 1 stopped when Patchwork closed"
        );
    }
}
