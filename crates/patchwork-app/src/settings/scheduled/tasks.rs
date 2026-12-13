//! Scheduled tasks as Settings holds them: how a schedule reads, and saving, running and removing one.

use std::sync::Arc;

use chrono::{Local, TimeZone};
use gpui::{AnyElement, Div, FontWeight, SharedString, div, prelude::*, px};
use patchwork_domain::provider::AgentKind;
use patchwork_client::local::core::scheduled::{RunOutcome, Schedule, Run, Task, Trigger, Weekday};
use patchwork_services::platform::now_ms;
use patchwork_domain::chats::AccessMode;

use crate::settings::{SettingsDialog, SettingsEvent};
use gpui::component::button::ButtonVariants as _;
use gpui::component::Sizable as _;
use patchwork_client::AppState;
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_xs, Theme};

pub(super) const DAYS: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];

/// The kinds of schedule the Repeats menu offers.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Repeats {
    Hourly,
    Daily,
    Weekdays,
    Weekly,
}

pub(super) const REPEATS: [(Repeats, &str); 4] = [
    (Repeats::Hourly, "Every few hours"),
    (Repeats::Daily, "Every day"),
    (Repeats::Weekdays, "Weekdays"),
    (Repeats::Weekly, "Days of the week"),
];

/// What the Starts menu offers.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Starts {
    Schedule,
    PullRequest,
    CheckFailed,
    Webhook,
}

pub(super) const STARTS: [(Starts, &str); 4] = [
    (Starts::Schedule, "On a schedule"),
    (Starts::PullRequest, "When a pull request opens"),
    (Starts::CheckFailed, "When a check fails"),
    (Starts::Webhook, "When a webhook is called"),
];

pub(super) fn starts(trigger: &Trigger) -> Starts {
    match trigger {
        Trigger::Schedule => Starts::Schedule,
        Trigger::PullRequestOpened => Starts::PullRequest,
        Trigger::CheckFailed => Starts::CheckFailed,
        Trigger::Webhook { .. } => Starts::Webhook,
    }
}

/// The names of the editor's fields start with this.
const PREFIX: &str = "sched-";

#[derive(Default)]
pub struct ScheduledState {
    pub(super) tasks: Option<Vec<Task>>,
    pub(super) asked: bool,
    /// The list is being read again, so Refresh shows it is busy.
    pub(super) refreshing: bool,
    pub(super) history: Option<String>,
    /// The task being edited, or a new one with an empty id.
    pub(super) editing: Option<Task>,
    pub(super) error: Option<String>,
    /// A save is on its way, so a second press of Save does not make the task twice.
    pub(super) saving: bool,
    /// Where webhook addresses start, `http://127.0.0.1:<port>/hooks/`, once the listener has
    /// a port.
    pub(super) webhook_base: Option<String>,
}

pub(super) fn repeats(schedule: &Schedule) -> Repeats {
    match schedule {
        Schedule::Hourly { .. } => Repeats::Hourly,
        Schedule::Daily { .. } => Repeats::Daily,
        Schedule::Weekdays { .. } => Repeats::Weekdays,
        Schedule::Weekly { .. } => Repeats::Weekly,
    }
}

/// The time of day a schedule runs at; `09:00` for one that runs every few hours.
pub(super) fn time_of(schedule: &Schedule) -> &str {
    match schedule {
        Schedule::Daily { time } | Schedule::Weekdays { time } | Schedule::Weekly { time, .. } => {
            time
        }
        Schedule::Hourly { .. } => "09:00",
    }
}

/// When a task last or next runs, in local time: `today 09:00`, `tomorrow 09:00`, `Tue 09:00`.
pub(super) fn when_label(at: Option<i64>) -> String {
    let Some(at) = at.and_then(|ms| Local.timestamp_millis_opt(ms).single()) else {
        return "not yet".into();
    };
    let days = (at.date_naive() - Local::now().date_naive()).num_days();
    let day = match days {
        -1 => "yesterday".to_string(),
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        _ => at.format("%a").to_string(),
    };
    format!("{day} {}", at.format("%H:%M"))
}

fn outcome(run: &Run) -> &'static str {
    match run.outcome {
        RunOutcome::Started => "Started",
        RunOutcome::Failed => "Failed",
        RunOutcome::Skipped => "Skipped",
    }
}

pub(super) fn history_rows(task: &Task, t: &Theme, cx: &mut Context<SettingsDialog>) -> Div {
    let chats = &AppState::get(cx).chats;
    let rows = task.recent_runs.iter().enumerate().map(|(index, run)| {
        let time = Local.timestamp_millis_opt(run.at).single().map_or_else(
            || "Unknown time".to_owned(),
            |at| at.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
        );
        let chat = run.chat_id.as_ref().map(|id| {
            if !chats.iter().any(|chat| chat.id == *id) {
                return div()
                    .text_color(t.text_muted)
                    .child("Chat unavailable")
                    .into_any_element();
            }
            let id = id.clone();
            patchwork_ui::button(SharedString::from(format!(
                "sched-open-{}-{index}",
                task.id
            )))
            .ghost()
            .small()
            .accessibility_label(format!("Open {} run at {time}", task.name))
            .child("Open chat")
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SettingsEvent::OpenChat(id.clone()))))
            .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(outcome(run))
                    .child(div().text_color(t.text_muted).child(time))
                    .children(chat),
            )
            .children(
                run.detail
                    .as_ref()
                    .filter(|text| !text.is_empty())
                    .map(|text| div().text_color(t.text_muted).child(text.clone())),
            )
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py_2()
        .text_size(px(patchwork_ui::fs_sm()))
        .children(rows)
}

pub(super) fn run_history(task: &Task, open: bool, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let Some(latest) = task.recent_runs.first() else {
        return div().child("Has not run yet").into_any_element();
    };
    let id = task.id.clone();
    let label = format!(
        "{} {} · History ({})",
        outcome(latest),
        when_label(Some(latest.at)),
        task.recent_runs.len()
    );
    patchwork_ui::button(SharedString::from(format!("sched-runs-{id}")))
        .ghost()
        .small()
        .icon(if open {
            IconName::CaretDown
        } else {
            IconName::CaretRight
        })
        .accessibility_label(format!("{} run history. {label}", task.name))
        .aria_expanded(open)
        .child(label)
        .on_click(cx.listener(move |d, _, _, cx| {
            d.scheduled.history = (!open).then(|| id.clone());
            cx.notify();
        }))
        .into_any_element()
}

pub(super) fn duplicate(task: &Task) -> Task {
    let trigger = match &task.trigger {
        Trigger::Webhook { .. } => Trigger::Webhook {
            token: String::new(),
        },
        trigger => trigger.clone(),
    };
    Task {
        name: format!("Copy of {}", task.name),
        prompt: task.prompt.clone(),
        schedule: task.schedule.clone(),
        project_id: task.project_id.clone(),
        model: task.model.clone(),
        access_mode: task.access_mode,
        enabled: false,
        trigger,
        ..blank(task.agent)
    }
}

/// A blank task, with the settings a new one starts from.
pub(super) fn blank(agent: AgentKind) -> Task {
    Task {
        id: String::new(),
        name: String::new(),
        prompt: String::new(),
        schedule: Schedule::Daily {
            time: "09:00".into(),
        },
        project_id: None,
        agent,
        model: None,
        access_mode: AccessMode::default(),
        enabled: true,
        last_run_at: None,
        next_run_at: None,
        created_at: now_ms() as i64,
        recent_runs: Vec::new(),
        trigger: Trigger::Schedule,
    }
}

/// A form field: a small label above its control (`Field`).
pub(super) fn labelled(label: &'static str, control: impl IntoElement, t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .text_size(px(fs_xs()))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.text_muted)
                .child(label),
        )
        .child(control)
}

impl SettingsDialog {
    pub(super) fn list_scheduled(&mut self, cx: &mut Context<Self>) {
        let core = Arc::clone(&self.core);
        self.scheduled.refreshing = true;
        cx.notify();
        self.run(
            move || (core.scheduled_tasks(), core.webhook_url("")),
            |d, (tasks, base), _| {
                d.scheduled.refreshing = false;
                d.scheduled.tasks = Some(tasks);
                d.scheduled.webhook_base = base;
            },
            cx,
        );
    }

    /// Runs `work` off the main thread, shows its error, then lists the tasks again.
    pub(super) fn scheduled_run(
        &mut self,
        work: impl FnOnce() -> Result<(), patchwork_client::local::core::Error> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.scheduled.error = None;
        self.run(
            work,
            |d, out, cx| {
                if let Err(e) = out {
                    d.scheduled.error = Some(e.to_string());
                }
                d.list_scheduled(cx);
            },
            cx,
        );
    }

    pub(super) fn edit_task(&mut self, task: Task, cx: &mut Context<Self>) {
        if self.scheduled.saving || self.scheduled.editing.is_some() {
            return;
        }
        self.drop_fields(PREFIX);
        self.scheduled.error = None;
        self.scheduled.editing = Some(task);
        cx.notify();
    }

    /// Escape closes the open task, unless it is saving. False when no task is open.
    pub(crate) fn cancel_task(&mut self, cx: &mut Context<Self>) -> bool {
        if self.scheduled.editing.is_none() {
            return false;
        }
        if !self.scheduled.saving {
            self.close_task(cx);
        }
        true
    }

    pub(super) fn close_task(&mut self, cx: &mut Context<Self>) {
        self.drop_fields(PREFIX);
        self.scheduled.editing = None;
        cx.notify();
    }

    pub(super) fn save_task(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.scheduled.editing.clone() else {
            return;
        };
        if std::mem::replace(&mut self.scheduled.saving, true) {
            return;
        }
        let core = Arc::clone(&self.core);
        self.scheduled.error = None;
        self.run(
            move || core.save_scheduled_task(task),
            |d, out, cx| {
                d.scheduled.saving = false;
                match out {
                    Ok(_) => {
                        d.close_task(cx);
                        d.list_scheduled(cx);
                    }
                    Err(e) => d.scheduled.error = Some(e.to_string()),
                }
            },
            cx,
        );
    }

    /// Changes the task being edited.
    pub(super) fn patch_task(&mut self, change: impl FnOnce(&mut Task), cx: &mut Context<Self>) {
        if let Some(task) = self.scheduled.editing.as_mut() {
            change(task);
        }
        cx.notify();
    }
}
