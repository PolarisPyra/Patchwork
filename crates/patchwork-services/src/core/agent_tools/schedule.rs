//! Scheduling work: Patchwork's scheduled tasks, cron lines, webhook triggers, suggested
//! automations, and a wakeup that sends this chat a message later.

// Rust guideline compliant 2026-10-09

use std::sync::Arc;
use std::time::Duration;

use patchwork_domain::chats::{CardAction, CardKind, ToolCard};
use serde_json::{Value, json};

use super::{Cx, notice, number, required, row, spec, text};
use crate::core::scheduled::{RunOutcome, Schedule, Task, Trigger, Weekday, describe};
use crate::core::{Core, Error};

pub(super) const CREATE: &str = "create_scheduled_task";
pub(super) const UPDATE: &str = "update_scheduled_task";
pub(super) const LIST: &str = "list_scheduled_tasks";
pub(super) const DELETE: &str = "delete_scheduled_task";
pub(super) const RUN: &str = "run_scheduled_task";
pub(super) const CRON: &str = "cron_create";
pub(super) const TRIGGER: &str = "remote_trigger";
pub(super) const WAKEUP: &str = "schedule_wakeup";
pub(super) const SUGGEST: &str = "suggest_automation";
pub(super) const RUNS: &str = "list_task_runs";

/// The longest a wakeup may wait.
const MOST_WAIT_SECS: u64 = 24 * 60 * 60;

/// The schema of a schedule argument.
fn schedule_schema() -> Value {
    json!({
        "type": "object",
        "description": "When it runs",
        "properties": {
            "type": {"type": "string", "enum": ["hourly", "daily", "weekdays", "weekly"]},
            "time": {"type": "string", "description": "HH:MM in local time, for daily, weekdays and weekly"},
            "days": {"type": "array", "items": {"type": "string", "enum": ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]}},
            "intervalHours": {"type": "integer", "minimum": 1},
        },
        "required": ["type"],
    })
}

/// The properties a new or changed task takes.
fn task_props() -> Value {
    json!({
        "name": {"type": "string"},
        "prompt": {"type": "string", "description": "What the task's chat is sent each time it runs"},
        "schedule": schedule_schema(),
        "in_project": {"type": "boolean", "description": "Run in this chat's project; true unless false"},
        "enabled": {"type": "boolean"},
    })
}

pub(super) fn tools() -> Vec<Value> {
    let mut update = task_props();
    update["task_id"] = json!({"type": "string"});
    vec![
        spec(
            CREATE,
            "Schedule a prompt to run on its own at set times, each run in a new chat, on this chat's agent and model.",
            task_props(),
            &["name", "prompt", "schedule"],
        ),
        spec(
            UPDATE,
            "Change a scheduled task; what is left out stays.",
            update,
            &["task_id"],
        ),
        spec(
            LIST,
            "List the scheduled tasks, with when each runs next.",
            json!({}),
            &[],
        ),
        spec(
            RUNS,
            "List a scheduled task's recent runs: when each started, whether it failed or was skipped, and the chat it ran in.",
            json!({"task_id": {"type": "string"}}),
            &["task_id"],
        ),
        spec(
            DELETE,
            "Delete a scheduled task.",
            json!({"task_id": {"type": "string"}}),
            &["task_id"],
        ),
        spec(
            RUN,
            "Run a scheduled task now.",
            json!({"task_id": {"type": "string"}}),
            &["task_id"],
        ),
        spec(
            CRON,
            "Schedule a prompt with a five-field cron line, such as \"30 9 * * 1-5\". Minutes and hours must be single numbers, or \"0 */N\" for every N hours.",
            json!({
                "name": {"type": "string"},
                "prompt": {"type": "string"},
                "cron": {"type": "string"},
            }),
            &["prompt", "cron"],
        ),
        spec(
            TRIGGER,
            "Make a task that a POST to a local web address starts, for CI or another service to call. Returns the address.",
            json!({
                "name": {"type": "string"},
                "prompt": {"type": "string", "description": "Sent with the request's body after it"},
            }),
            &["name", "prompt"],
        ),
        spec(
            WAKEUP,
            "Send this chat a message after a delay, to check back on something without the person asking. Kept while Patchwork runs.",
            json!({
                "delay_seconds": {"type": "integer", "minimum": 10},
                "prompt": {"type": "string", "description": "The message this chat gets then"},
                "reason": {"type": "string"},
            }),
            &["delay_seconds", "prompt"],
        ),
        spec(
            SUGGEST,
            "Suggest a scheduled task the person can create with one click, for work that recurs.",
            task_props(),
            &["name", "prompt", "schedule"],
        ),
    ]
}

pub(super) fn call(cx: &Cx<'_>, tool: &str, args: &Value) -> Option<Result<String, Error>> {
    Some(match tool {
        CREATE => create(cx, args),
        UPDATE => update(cx, args),
        LIST => Ok(list(cx)),
        DELETE => delete(cx, args),
        RUN => run(cx, args),
        CRON => cron(cx, args),
        TRIGGER => trigger(cx, args),
        WAKEUP => wakeup(cx, args),
        SUGGEST => suggest(args),
        RUNS => runs(cx, args),
        _ => return None,
    })
}

/// The schedule `value` describes.
fn parse_schedule(value: &Value) -> Result<Schedule, Error> {
    let mut value = value.clone();
    if let Some(kind) = value["type"].as_str() {
        value["type"] = json!(kind.to_lowercase());
    }
    serde_json::from_value(value)
        .map_err(|e| format!("The schedule is not one Patchwork runs: {e}").into())
}

/// A new task from `args`, run as this chat runs.
fn new_task(cx: &Cx<'_>, name: &str, prompt: &str, schedule: Schedule, trigger: Trigger) -> Task {
    Task {
        id: String::new(),
        name: name.to_string(),
        prompt: prompt.to_string(),
        schedule,
        project_id: cx.chat.project_id.clone(),
        agent: cx.chat.agent,
        model: cx.chat.model.clone(),
        access_mode: cx.chat.access_mode,
        enabled: true,
        last_run_at: None,
        next_run_at: None,
        created_at: crate::server::now_ms(),
        recent_runs: Vec::new(),
        trigger,
    }
}

/// When a task next runs, as people read it.
fn next_text(task: &Task) -> String {
    task.next_run_at
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|at| {
            at.with_timezone(&chrono::Local)
                .format("%a %b %-d, %H:%M")
                .to_string()
        })
        .map_or_else(
            || "Not scheduled".to_string(),
            |at| format!("Next run {at}"),
        )
}

/// The card of the saved task `task`.
fn task_card(title: &str, task: &Task) -> ToolCard {
    let mut card = ToolCard::new(CardKind::Schedule, title)
        .body(task.prompt.clone())
        .row(row(task.name.clone(), describe(&task.schedule)))
        .row(row(next_text(task), if task.enabled { "" } else { "Off" }))
        .action(CardAction::RunTool {
            label: "Run now".into(),
            tool: RUN.into(),
            args: json!({"task_id": task.id}).to_string(),
        })
        .data(json!({"task_id": task.id}));
    if !task.trigger.is_schedule() {
        card.rows.clear();
    }
    card
}

fn create(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let schedule = parse_schedule(&args["schedule"])?;
    let mut task = new_task(
        cx,
        required(args, "name")?,
        required(args, "prompt")?,
        schedule,
        Trigger::Schedule,
    );
    if args["in_project"].as_bool() == Some(false) {
        task.project_id = None;
    }
    task.enabled = args["enabled"].as_bool().unwrap_or(true);
    cx.confirm(
        "Create a scheduled task?",
        &format!(
            "{}\n{}\n{}",
            task.name,
            describe(&task.schedule),
            task.prompt
        ),
    )?;
    let task = cx.core.save_scheduled_task(task)?;
    Ok(task_card("Scheduled", &task).to_json())
}

/// The scheduled task `args` names.
fn find(core: &Core, args: &Value) -> Result<Task, Error> {
    let id = required(args, "task_id")?;
    core.scheduled_tasks()
        .into_iter()
        .find(|t| t.id == id || t.name.eq_ignore_ascii_case(id))
        .ok_or_else(|| format!("No scheduled task is {id}; list_scheduled_tasks lists them").into())
}

fn update(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let mut task = find(cx.core, args)?;
    if task.access_mode.rank() > cx.chat.access_mode.rank() {
        return Err(
            "This chat cannot modify a scheduled task with wider access than its own".into(),
        );
    }
    if !text(args, "name").is_empty() {
        task.name = text(args, "name").to_string();
    }
    if !text(args, "prompt").is_empty() {
        task.prompt = text(args, "prompt").to_string();
    }
    if args["schedule"].is_object() {
        task.schedule = parse_schedule(&args["schedule"])?;
    }
    if let Some(on) = args["enabled"].as_bool() {
        task.enabled = on;
    }
    match args["in_project"].as_bool() {
        Some(false) => task.project_id = None,
        Some(true) => task.project_id.clone_from(&cx.chat.project_id),
        None => {}
    }
    cx.confirm(
        "Update a scheduled task?",
        &format!(
            "{}\n{}\n{}",
            task.name,
            describe(&task.schedule),
            task.prompt
        ),
    )?;
    let task = cx.core.save_scheduled_task(task)?;
    Ok(task_card("Scheduled task changed", &task).to_json())
}

fn list(cx: &Cx<'_>) -> String {
    let tasks = cx.core.scheduled_tasks();
    let mut card = ToolCard::new(
        CardKind::Schedule,
        super::count(tasks.len(), "scheduled task", "scheduled tasks"),
    );
    let mut data = Vec::new();
    for task in &tasks {
        let when = if task.trigger.is_schedule() {
            describe(&task.schedule)
        } else {
            "On an event".into()
        };
        card = card.row(row(
            task.name.clone(),
            format!("{when}. {}", next_text(task)),
        ));
        data.push(json!({"id": task.id, "name": task.name, "enabled": task.enabled, "prompt": task.prompt}));
    }
    card.data(Value::Array(data)).to_json()
}

/// A time in Unix milliseconds as people read it.
fn when_text(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map_or_else(String::new, |at| {
        at.with_timezone(&chrono::Local)
            .format("%a %b %-d, %H:%M")
            .to_string()
    })
}

fn runs(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let task = find(cx.core, args)?;
    let mut card = ToolCard::new(
        CardKind::Schedule,
        format!(
            "{}, {}",
            task.name,
            super::count(task.recent_runs.len(), "run", "runs")
        ),
    );
    if task.recent_runs.is_empty() {
        card = card.body("It has not run yet.");
    }
    let mut data = Vec::new();
    for run in &task.recent_runs {
        let outcome = match run.outcome {
            RunOutcome::Started => "Ran",
            RunOutcome::Failed => "Failed",
            RunOutcome::Skipped => "Skipped",
        };
        let detail = run.detail.clone().unwrap_or_default();
        let mut r = row(when_text(run.at), outcome);
        if !detail.is_empty() {
            r.detail = format!("{outcome}: {detail}");
        }
        card = card.row(r);
        data.push(
            json!({"at": run.at, "outcome": outcome, "chat_id": run.chat_id, "detail": detail}),
        );
    }
    if let Some(chat_id) = task.recent_runs.iter().find_map(|r| r.chat_id.clone()) {
        card = card.action(CardAction::OpenChat {
            label: "Open last run".into(),
            chat_id,
        });
    }
    Ok(card.data(Value::Array(data)).to_json())
}

fn delete(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let task = find(cx.core, args)?;
    cx.confirm("Delete a scheduled task", &task.name)?;
    cx.core.remove_scheduled_task(&task.id)?;
    Ok(notice(
        CardKind::Schedule,
        format!("Deleted {}", task.name),
        "",
    ))
}

fn run(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let task = find(cx.core, args)?;
    if !cx.clicked && task.access_mode.rank() > cx.chat.access_mode.rank() {
        return Err("This chat cannot run a scheduled task with wider access than its own".into());
    }
    cx.confirm(
        "Run a scheduled task now?",
        &format!("{}\n{}", task.name, task.prompt),
    )?;
    let chat = cx.core.run_scheduled_task(&task.id)?;
    Ok(
        ToolCard::new(CardKind::Schedule, format!("Started {}", task.name))
            .action(CardAction::OpenChat {
                label: "Open chat".into(),
                chat_id: chat.id.clone(),
            })
            .data(json!({"chat_id": chat.id}))
            .to_json(),
    )
}

/// The days a cron day-of-week field names, Monday first, or None for every day.
fn cron_days(field: &str) -> Result<Option<Vec<Weekday>>, Error> {
    const DAYS: [Weekday; 7] = [
        Weekday::Sun,
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
    ];
    if field == "*" || field == "?" {
        return Ok(None);
    }
    let mut picked = [false; 7];
    for part in field.split(',') {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        let day = |s: &str| -> Result<usize, Error> {
            let n: usize = s
                .parse()
                .map_err(|e| format!("{s} is not a day number 0 to 7: {e}"))?;
            if n > 7 {
                return Err(format!("{s} is not a day number 0 to 7").into());
            }
            Ok(n % 7)
        };
        let (a, b) = (day(from)?, day(to)?);
        let mut d = a;
        loop {
            picked[d] = true;
            if d == b {
                break;
            }
            d = (d + 1) % 7;
        }
    }
    let days: Vec<Weekday> = (1..=7)
        .map(|i| i % 7)
        .filter(|&i| picked[i])
        .map(|i| DAYS[i])
        .collect();
    Ok(Some(days))
}

/// The schedule a five-field cron line stands for.
pub(super) fn cron_schedule(line: &str) -> Result<Schedule, Error> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    let [minute, hour, dom, month, dow] = fields[..] else {
        return Err("A cron line has five fields: minute hour day month weekday".into());
    };
    if dom != "*" || month != "*" {
        return Err("Patchwork's schedules repeat by day of the week; use * for the day of the month and the month".into());
    }
    let m: u32 = minute
        .parse()
        .map_err(|e| format!("{minute} is not one minute: {e}"))?;
    if m > 59 {
        return Err("The minute or hour is out of range".into());
    }
    if let Some(every) = hour.strip_prefix("*/") {
        let interval_hours: u32 = every
            .parse()
            .map_err(|e| format!("{hour} is not every N hours: {e}"))?;
        if interval_hours == 0 {
            return Err("Every N hours needs N at least 1".into());
        }
        if m != 0 {
            return Err("An hourly schedule must run at minute 0: use 0 */N".into());
        }
        if dow != "*" {
            return Err("An hourly schedule runs every day; use * for the weekday".into());
        }
        return Ok(Schedule::Hourly { interval_hours });
    }
    if hour == "*" {
        if m != 0 {
            return Err("An hourly schedule must run at minute 0: use 0 * * * *".into());
        }
        if dow != "*" {
            return Err("An hourly schedule runs every day; use * for the weekday".into());
        }
        return Ok(Schedule::Hourly { interval_hours: 1 });
    }
    let h: u32 = hour
        .parse()
        .map_err(|e| format!("{hour} is not one hour: {e}"))?;
    if h > 23 {
        return Err("The minute or hour is out of range".into());
    }
    let time = format!("{h:02}:{m:02}");
    Ok(match cron_days(dow)? {
        None => Schedule::Daily { time },
        Some(days)
            if days
                == [
                    Weekday::Mon,
                    Weekday::Tue,
                    Weekday::Wed,
                    Weekday::Thu,
                    Weekday::Fri,
                ] =>
        {
            Schedule::Weekdays { time }
        }
        Some(days) if days.len() == 7 => Schedule::Daily { time },
        Some(days) => Schedule::Weekly { days, time },
    })
}

fn cron(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let line = required(args, "cron")?;
    let schedule = cron_schedule(line)?;
    let prompt = required(args, "prompt")?;
    let name = match text(args, "name") {
        "" => crate::core::chats::title::title_from(prompt),
        name => name.to_string(),
    };
    cx.confirm(
        "Create a cron schedule?",
        &format!("{name} ({line})\n{prompt}"),
    )?;
    let task =
        cx.core
            .save_scheduled_task(new_task(cx, &name, prompt, schedule, Trigger::Schedule))?;
    Ok(task_card(&format!("Scheduled from {line}"), &task).to_json())
}

fn trigger(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let task = new_task(
        cx,
        required(args, "name")?,
        required(args, "prompt")?,
        Schedule::Daily {
            time: "09:00".into(),
        },
        Trigger::Webhook {
            token: String::new(),
        },
    );
    cx.confirm(
        "Create a webhook trigger?",
        &format!("{}\n{}", task.name, task.prompt),
    )?;
    let task = cx.core.save_scheduled_task(task)?;
    let Trigger::Webhook { token } = &task.trigger else {
        return Err("The trigger was not saved as a webhook".into());
    };
    let url = cx
        .core
        .webhook_url(token)
        .ok_or("Patchwork is not listening for webhooks yet; try again in a moment")?;
    Ok(ToolCard::new(
        CardKind::Schedule,
        format!("{} starts on a POST", task.name),
    )
    .body(task.prompt.clone())
    .row(row(url.clone(), "Only this computer can reach it"))
    .action(CardAction::Copy {
        label: "Copy address".into(),
        text: url.clone(),
    })
    .data(json!({"task_id": task.id, "url": url}))
    .to_json())
}

fn wakeup(cx: &Cx<'_>, args: &Value) -> Result<String, Error> {
    let delay = number(args, "delay_seconds", 0).clamp(10, MOST_WAIT_SECS);
    let prompt = required(args, "prompt")?.to_string();
    cx.confirm(
        "Schedule a chat wakeup?",
        &format!("In {delay}s:\n{prompt}"),
    )?;
    let core: Arc<Core> = Arc::clone(cx.core);
    let chat_id = cx.chat.id.clone();
    std::thread::Builder::new()
        .name("agent-wakeup".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(delay));
            if let Err(e) = core.chats().send(&chat_id, prompt, Vec::new(), true) {
                log::warn!(error:% = e; "a scheduled wakeup could not reach its chat: {{error}}");
            }
        })
        .map_err(|e| format!("Could not set the wakeup: {e}"))?;
    let at = chrono::Local::now() + chrono::Duration::seconds(i64::try_from(delay).unwrap_or(0));
    Ok(notice(
        CardKind::Schedule,
        format!("Checking back at {}", at.format("%H:%M")),
        text(args, "reason"),
    ))
}

fn suggest(args: &Value) -> Result<String, Error> {
    let schedule = parse_schedule(&args["schedule"])?;
    let name = required(args, "name")?;
    let prompt = required(args, "prompt")?;
    Ok(
        ToolCard::new(CardKind::Schedule, format!("Automate {name}?"))
            .body(prompt)
            .row(row(name, describe(&schedule)))
            .action(CardAction::RunTool {
                label: "Create".into(),
                tool: CREATE.into(),
                args: args.to_string(),
            })
            .to_json(),
    )
}
