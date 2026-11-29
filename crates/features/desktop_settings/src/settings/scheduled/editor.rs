//! The form for one scheduled task.

// Rust guideline compliant 2026-10-09

use gpui::component::clipboard::Clipboard;
use gpui::component::button::ButtonVariants as _;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use patchwork_views_logos::{AGENT_KINDS, agent_label};
use gpui::{Div, Role, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::scheduled::{Schedule, Trigger, Weekday};

use crate::settings::controls::{FieldKind, chip, form_footer, switch};
use crate::settings::SettingsDialog;
use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, fs_xs, theme};

use patchwork_design_icons::icon;
use patchwork_design_theme::font_mono;
use crate::settings::controls::ACCESS_MODES as MODES;
use super::tasks::{DAYS, REPEATS, Repeats, STARTS, Starts, labelled, repeats, starts, time_of};

/// The form for one task (`TaskEditor`).
pub(super) fn editor(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> Option<Div> {
    let t = *theme(cx);
    let draft = d.scheduled.editing.clone()?;
    // A routine runs as its agent, which works only in the projects linked to it.
    let runs_as = draft
        .agent_id
        .as_ref()
        .and_then(|id| d.scheduled.agents.iter().find(|b| &b.id == id))
        .cloned();
    let projects: Vec<_> = d
        .settings
        .projects
        .iter()
        .filter(|p| runs_as.as_ref().is_none_or(|b| b.projects.contains(&p.id)))
        .cloned()
        .collect();
    let own = if runs_as.is_some() {
        "The agent's own folder"
    } else {
        "A chat in a scratch folder"
    };

    let name = d.field(
        "sched-name",
        "Name",
        &draft.name,
        "Weekly report",
        FieldKind {
            live: true,
            ..Default::default()
        },
        |d, text, cx| d.patch_task(|task| task.name = text, cx),
        window,
        cx,
    );
    let prompt = d.field(
        "sched-prompt",
        "Prompt",
        &draft.prompt,
        "The prompt the task starts with.",
        FieldKind {
            live: true,
            lines: true,
            ..Default::default()
        },
        |d, text, cx| d.patch_task(|task| task.prompt = text, cx),
        window,
        cx,
    );

    let start = starts(&draft.trigger);
    let starts_select = d.select(
        "sched-starts",
        "Starts",
        STARTS
            .iter()
            .find(|(s, _)| *s == start)
            .map_or("", |(_, l)| l),
        STARTS.iter().map(|&(s, label)| (s, label.into())).collect(),
        &start,
        |d, s, cx| {
            d.patch_task(
                |task| {
                    // A webhook keeps its address while it stays a webhook.
                    if starts(&task.trigger) == s {
                        return;
                    }
                    task.trigger = match s {
                        Starts::Schedule => Trigger::Schedule,
                        Starts::PullRequest => Trigger::PullRequestOpened,
                        Starts::CheckFailed => Trigger::CheckFailed,
                        Starts::Webhook => Trigger::Webhook {
                            token: String::new(),
                        },
                    };
                },
                cx,
            );
        },
        window,
        cx,
    );
    let event_note = match &draft.trigger {
        Trigger::Schedule => None,
        Trigger::PullRequestOpened | Trigger::CheckFailed => Some(
            div()
                .text_size(px(fs_xs()))
                .text_color(t.text_subtle)
                .child(
                    "Patchwork asks the project's GitHub repository through gh once a minute while \
                     it is open. What is already there when the task is saved does not start it.",
                )
                .into_any_element(),
        ),
        Trigger::Webhook { token } => {
            let url = d
                .scheduled
                .webhook_base
                .as_ref()
                .filter(|_| !token.is_empty())
                .map(|base| format!("{base}{token}"));
            Some(match url {
                Some(url) => {
                    let copied = url.clone();
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .id("sched-webhook-url")
                                        .role(Role::Label)
                                        .aria_label("Webhook address")
                                        .min_w_0()
                                        .truncate()
                                        .px_2()
                                        .py_1()
                                        .bg(t.bg_editor)
                                        .font_family(font_mono())
                                        .text_size(px(fs_sm()))
                                        .child(url),
                                )
                                .child(
                                    Clipboard::new("sched-webhook-copy")
                                        .small()
                                        .accessibility_label("Copy webhook address")
                                        .value(copied),
                                ),
                        )
                        .into_any_element()
                }
                None => div().into_any_element(),
            })
        }
    };
    let on_schedule = draft.trigger.is_schedule();

    let kind = repeats(&draft.schedule);
    let at = time_of(&draft.schedule).to_string();
    let repeats_select = d.select(
        "sched-repeats",
        "How often",
        REPEATS
            .iter()
            .find(|(r, _)| *r == kind)
            .map_or("", |(_, l)| l),
        REPEATS
            .iter()
            .map(|&(r, label)| (r, label.into()))
            .collect(),
        &kind,
        {
            let at = at.clone();
            move |d, r, cx| {
                d.drop_fields("sched-every");
                d.drop_fields("sched-at");
                let at = at.clone();
                d.patch_task(
                    |task| {
                        task.schedule = match r {
                            Repeats::Hourly => Schedule::Hourly { interval_hours: 6 },
                            Repeats::Daily => Schedule::Daily { time: at },
                            Repeats::Weekdays => Schedule::Weekdays { time: at },
                            Repeats::Weekly => Schedule::Weekly {
                                days: vec![Weekday::Mon],
                                time: at,
                            },
                        };
                    },
                    cx,
                );
            }
        },
        window,
        cx,
    );

    let when = if let Schedule::Hourly { interval_hours } = draft.schedule {
        let hours = d.field(
            "sched-every",
            "Hours between runs",
            &interval_hours.to_string(),
            "",
            FieldKind {
                live: true,
                ..Default::default()
            },
            |d, text, cx| {
                let hours = text.trim().parse::<u32>().unwrap_or(1).clamp(1, 168);
                d.patch_task(
                    |task| {
                        task.schedule = Schedule::Hourly {
                            interval_hours: hours,
                        }
                    },
                    cx,
                );
            },
            window,
            cx,
        );
        labelled(
            "Every",
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(fs_sm()))
                .text_color(t.text_muted)
                .child(hours.w(px(56.)))
                .child("hours"),
            &t,
        )
    } else {
        let time = d.field(
            "sched-at",
            "Time of day",
            &at,
            "09:00",
            FieldKind {
                live: true,
                ..Default::default()
            },
            |d, text, cx| {
                // Only a whole `HH:MM` is kept; the field shows the saved time again once left.
                let Ok(time) = chrono::NaiveTime::parse_from_str(text.trim(), "%H:%M") else {
                    return;
                };
                let time = time.format("%H:%M").to_string();
                d.patch_task(
                    |task| match &mut task.schedule {
                        Schedule::Daily { time: at }
                        | Schedule::Weekdays { time: at }
                        | Schedule::Weekly { time: at, .. } => *at = time,
                        Schedule::Hourly { .. } => {}
                    },
                    cx,
                );
            },
            window,
            cx,
        );
        labelled("At", time.w_24(), &t)
    };

    let days = if let Schedule::Weekly { days, .. } = &draft.schedule {
        let chips = DAYS.iter().map(|&day| {
            let on = days.contains(&day);
            chip(
                SharedString::from(format!("sched-day-{}", day.short())),
                day.short(),
                on,
                &t,
            )
            .child(day.short())
            .on_click(cx.listener(move |d, _, _, cx| {
                d.patch_task(
                    |task| {
                        if let Schedule::Weekly { days, .. } = &mut task.schedule {
                            if on {
                                days.retain(|d| *d != day);
                            } else {
                                days.push(day);
                            }
                        }
                    },
                    cx,
                );
            }))
        });
        Some(labelled(
            "On",
            div().flex().items_center().gap_0p5().children(chips),
            &t,
        ))
    } else {
        None
    };

    let place = draft
        .project_id
        .as_ref()
        .and_then(|id| projects.iter().find(|p| p.id == *id))
        .map_or_else(|| own.to_string(), |p| p.name.clone());
    let where_options = std::iter::once((None, SharedString::from(own)))
        .chain(
            projects
                .iter()
                .map(|p| (Some(p.id.clone()), SharedString::from(p.name.clone()))),
        )
        .collect();
    let where_select = d
        .select(
            "sched-where",
            "Project",
            place,
            where_options,
            &draft.project_id,
            |d, id, cx| d.patch_task(|task| task.project_id = id, cx),
            window,
            cx,
        )
        .w_full();
    let agent = draft.agent;
    let agent_select = d.select(
        "sched-agent",
        "Agent",
        agent_label(agent),
        AGENT_KINDS
            .iter()
            .map(|&kind| (kind, agent_label(kind).into()))
            .collect(),
        &agent,
        |d, kind, cx| {
            d.patch_task(
                |task| {
                    task.agent = kind;
                    task.model = None;
                },
                cx,
            );
        },
        window,
        cx,
    );
    let mode = draft.access_mode;
    let mode_select = d.select(
        "sched-access",
        "Access mode",
        MODES
            .iter()
            .find(|(m, _)| *m == mode)
            .map_or("", |(_, l)| l),
        MODES.iter().map(|&(m, label)| (m, label.into())).collect(),
        &mode,
        |d, m, cx| d.patch_task(|task| task.access_mode = m, cx),
        window,
        cx,
    );
    let path = draft
        .project_id
        .as_ref()
        .and_then(|id| projects.iter().find(|p| p.id == *id))
        .map(|p| p.path.clone());

    let ready = !draft.name.trim().is_empty() && !draft.prompt.trim().is_empty();
    let enabled = draft.enabled;
    Some(
        div()
            .mt_3()
            .flex()
            .flex_col()
            .gap_3()
            .border_1()
            .border_color(t.border_strong)
            .bg(t.bg_panel)
            .p_4()
            .child(labelled("Name", name, &t))
            .child(labelled("Prompt", prompt, &t))
            .child(labelled("Starts", starts_select, &t))
            .children(event_note)
            .when(on_schedule, |form| {
                form.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap_3()
                        .child(labelled("Repeats", repeats_select, &t))
                        .child(when)
                        .children(days),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_3()
                    .child(
                        labelled(
                            "Where",
                            div().flex().flex_col().gap_1().child(where_select),
                            &t,
                        )
                        .min_w(px(200.))
                        .flex_1(),
                    )
                    .map(|row| match &runs_as {
                        Some(agent) => row.child(labelled(
                            "Agent",
                            div()
                                .h_7()
                                .flex()
                                .items_center()
                                .text_size(px(fs_sm()))
                                .child(agent.name.clone()),
                            &t,
                        )),
                        None => row
                            .child(labelled("Agent", agent_select, &t))
                            .child(labelled("Access", mode_select, &t)),
                    }),
            )
            .children(path.map(|path| {
                div()
                    .mt(px(-4.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_subtle)
                    .child(icon(IconName::FolderSimple, 12.))
                    .child(path)
            }))
            .child(
                form_footer(&t)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(fs_sm()))
                            .text_color(t.text_muted)
                            .child("Enabled")
                            .child(
                                switch("sched-enabled", "Task is enabled", enabled, &t).on_click(
                                    cx.listener(move |d, _, _, cx| {
                                        d.patch_task(|task| task.enabled = !enabled, cx);
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                patchwork_design_theme::button("sched-cancel")
                                    .small()
                                    .label("Cancel")
                                    .on_click(cx.listener(|d, _, _, cx| d.close_task(cx))),
                            )
                            .child(
                                patchwork_design_theme::button("sched-save")
                                    .primary()
                                    .small()
                                    .disabled(!ready)
                                    .label("Save task")
                                    .map(|b| {
                                        if ready {
                                            b.on_click(cx.listener(|d, _, _, cx| d.save_task(cx)))
                                        } else {
                                            b
                                        }
                                    }),
                            ),
                    ),
            ),
    )
}
