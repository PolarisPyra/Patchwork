use gpui::{App};
use loom_core::{Element};
use patchwork_client::{Features, Session};
use patchwork_ui::{fs_sm, fs_xs, theme};
use crate::shared::time::{now_ms};
use crate::shared::{Haptic, TOUCH, count, haptic};
use patchwork_protocol::messages::{Message, MessageStatus, PlanStep, PlanStepStatus};
use crate::screens::chat::{gate, running};
use crate::shell::{Shell};
use crate::ui::{markdown, Cx, Ui as _, col, icon, row, text};

use super::activity::{
    Tone, Activity, WorkItem, waiting_activity, working_activity, working_items, queued_display,
    plan_of, plan_done,
};
use super::send::{pull_queued_to_draft};
use super::{STRIP_PAD, SMALL, PLAN_MOST};

/// A small round button in the dock.
pub(super) fn small_button(
    key: String,
    glyph: &str,
    label: &str,
    cx: &App,
    act: impl Fn(&mut Shell, &mut Cx<'_>) + 'static,
) -> Element {
    let t = theme(cx);
    row()
        .with_key(key)
        .w(SMALL)
        .h(SMALL)
        .justify("center")
        .radius(SMALL / 2.0)
        .press(t.bg_hover)
        .label(label)
        .with_child(icon(glyph, 13.0, t.text_muted))
        .tap(act)
}

fn working_bar(
    shell: &Shell,
    activity: Activity,
    items: Vec<WorkItem>,
    plan: Option<&[PlanStep]>,
    goal: bool,
    cx: &App,
) -> Element {
    let t = theme(cx);
    let open = shell.screens.chat.working_open && !items.is_empty();
    let tint = match activity.tone {
        Tone::Working => t.text_muted,
        Tone::Waiting => t.warning,
    };
    let mut bar = row()
        .with_key("working-bar")
        .min_h(TOUCH)
        .pad_h(STRIP_PAD)
        .gap(8.0)
        .align("center");
    bar = bar.with_child(if activity.tone == Tone::Waiting {
        text(activity.label)
            .with_key("working-label")
            .size(fs_sm())
            .fg(tint)
            .lines(1)
            .grow(1.0)
    } else {
        row().with_key("working-label").grow(1.0)
    });
    if goal || activity.elapsed.is_some() {
        let mut time = row().with_key("working-time").gap(4.0).align("center");
        if goal {
            time = time.with_child(icon("target", 13.0, t.text_muted).with_key("working-goal"));
        }
        if let Some(elapsed) = activity.elapsed {
            time = time.with_child(
                text(elapsed)
                    .with_key("working-elapsed")
                    .size(fs_xs())
                    .fg(if goal { t.text_muted } else { t.text_subtle }),
            );
        }
        bar = bar.with_child(time);
    }
    if let Some(steps) = plan {
        let plan_open = shell.screens.chat.plan_open;
        let plan_tint = if plan_open { t.text } else { t.text_muted };
        bar = bar.with_child(
            row()
                .with_key("plan-toggle")
                .min_h(TOUCH)
                .gap(4.0)
                .align("center")
                .pad_h(8.0)
                .radius(TOUCH / 2.0)
                .press(t.bg_hover)
                .label(if plan_open { "Hide plan" } else { "Show plan" })
                .with_child(icon("list-checks", 13.0, plan_tint))
                .with_child(
                    text(format!("{}/{}", plan_done(steps), steps.len()))
                        .size(fs_xs())
                        .fg(plan_tint),
                )
                .tap(|shell, _| {
                    let state = &mut shell.screens.chat;
                    state.plan_open = !state.plan_open;
                    shell.refresh();
                }),
        );
    }
    if !items.is_empty() {
        bar = bar.with_child(
            row()
                .with_key("tasks-toggle")
                .min_h(TOUCH)
                .gap(4.0)
                .align("center")
                .pad_h(8.0)
                .radius(TOUCH / 2.0)
                .press(t.bg_hover)
                .label(if open { "Hide tasks" } else { "Show tasks" })
                .with_child(
                    text(count(items.len(), "task", "tasks"))
                        .size(fs_xs())
                        .fg(t.text_muted),
                )
                .with_child(icon(
                    if open { "caret-down" } else { "caret-up" },
                    13.0,
                    t.text_muted,
                ))
                .tap(|shell, _| {
                    let state = &mut shell.screens.chat;
                    state.working_open = !state.working_open;
                    shell.refresh();
                }),
        );
    }
    let mut block = col().with_key("working").with_child(bar);
    if open {
        for (ix, item) in items.into_iter().enumerate() {
            let mut lines = col().with_key("work-text").grow(1.0).with_child(
                text(item.label)
                    .with_key("work-label")
                    .prop("font_family", "mono")
                    .size(fs_xs())
                    .fg(if item.tone == Tone::Waiting {
                        t.warning
                    } else {
                        t.text
                    })
                    .lines(1),
            );
            if let Some(detail) = item.detail {
                lines = lines.with_child(
                    text(detail)
                        .with_key("work-detail")
                        .size(fs_xs())
                        .fg(t.text_muted)
                        .lines(2),
                );
            }
            let mut line = row()
                .with_key(format!("work-{ix}"))
                .pad_h(STRIP_PAD)
                .pad_v(4.0)
                .gap(8.0)
                .with_child(lines);
            if let Some(elapsed) = item.elapsed {
                line = line.with_child(
                    text(elapsed)
                        .with_key("work-elapsed")
                        .size(fs_xs())
                        .fg(t.text_subtle),
                );
            }
            block = block.with_child(line);
        }
    }
    block
}

fn plan_steps_list(steps: &[PlanStep], cx: &App) -> Element {
    let t = theme(cx);
    let mut list = col().pad_h(STRIP_PAD).pad_bottom(8.0).gap(6.0);
    for (ix, step) in steps.iter().enumerate() {
        let (glyph, tint, fg) = match step.status {
            PlanStepStatus::Completed => ("check", t.text_subtle, t.text_muted),
            PlanStepStatus::InProgress => ("circle", t.accent_text, t.text),
            _ => ("circle", t.text_subtle, t.text),
        };
        list = list.with_child(
            row()
                .with_key(format!("step-{ix}"))
                .align("start")
                .gap(8.0)
                .with_child(icon(glyph, 13.0, tint))
                .with_child(
                    markdown::inline(step.text.trim(), fs_sm(), fg, false, false, cx).grow(1.0),
                ),
        );
    }
    crate::ui::scroll()
        .with_key("plan-steps")
        .prop("grow", 0.0_f32)
        .max_h(PLAN_MOST)
        .with_child(list)
}

fn goal_row(cx: &App) -> Element {
    let t = theme(cx);
    row()
        .with_key("goal-status")
        .min_h(34.0)
        .pad_h(STRIP_PAD)
        .gap(4.0)
        .align("center")
        .justify("end")
        .with_child(icon("target", 13.0, t.text_muted))
        .with_child(text("Goal").size(fs_xs()).fg(t.text_muted))
}

/// The messages waiting their turn: each can be steered into the running turn while one runs,
/// edited back into the draft, or dropped.
fn queued_tray(shell: &Shell, waiting: &[&Message], steer: bool, cx: &App) -> Element {
    let t = theme(cx);
    let multi = waiting.len() > 1;
    let collapsed = multi && shell.screens.chat.queue_collapsed;
    let mut tray = col().with_key("queued");
    if multi {
        tray = tray.with_child(
            row()
                .with_key("queued-header")
                .min_h(TOUCH)
                .pad_h(STRIP_PAD)
                .gap(8.0)
                .press(t.bg_hover)
                .label(if collapsed {
                    "Show queued"
                } else {
                    "Hide queued"
                })
                .with_child(
                    text(format!("Up next \u{b7} {} queued", waiting.len()))
                        .size(fs_xs())
                        .fg(t.text_subtle)
                        .grow(1.0),
                )
                .with_child(icon(
                    if collapsed { "caret-down" } else { "caret-up" },
                    13.0,
                    t.text_muted,
                ))
                .tap(|shell, _| {
                    let state = &mut shell.screens.chat;
                    state.queue_collapsed = !state.queue_collapsed;
                    shell.refresh();
                }),
        );
    }
    let shown = if collapsed { &waiting[..1] } else { waiting };
    for m in shown {
        let (words, files) = queued_display(m);
        let mut body = col().with_key("queued-body").grow(1.0).gap(2.0);
        if !multi {
            body = body.with_child(
                text("Up next")
                    .with_key("queued-up-next")
                    .size(fs_xs())
                    .fg(t.text_subtle),
            );
        }
        if !words.is_empty() {
            body = body.with_child(
                text(words.clone())
                    .with_key("queued-words")
                    .size(fs_sm())
                    .fg(t.text)
                    .lines(2),
            );
        }
        if files > 0 {
            body = body.with_child(
                row()
                    .with_key("queued-files")
                    .gap(4.0)
                    .with_child(icon("paperclip", 13.0, t.text_subtle))
                    .with_child(
                        text(count(files, "attachment", "attachments"))
                            .size(fs_xs())
                            .fg(t.text_subtle),
                    ),
            );
        }
        if words.is_empty() && files == 0 {
            body = body.with_child(
                text("Queued message")
                    .with_key("queued-empty")
                    .size(fs_sm())
                    .fg(t.text_muted),
            );
        }
        let mut line = row()
            .with_key(format!("q:{}", m.id))
            .pad_h(STRIP_PAD)
            .pad_v(8.0)
            .gap(6.0)
            .with_child(body);
        let (edit_id, edit_text) = (m.id.clone(), words.clone());
        line = line.with_child(small_button(
            format!("edit-{}", m.id),
            "pencil-simple",
            "Edit",
            cx,
            move |shell, cx| pull_queued_to_draft(shell, edit_id.clone(), &edit_text, cx),
        ));
        if steer {
            let id = m.id.clone();
            line = line.with_child(
                row()
                    .with_key(format!("steer-{}", m.id))
                    .h(SMALL)
                    .pad_h(10.0)
                    .gap(4.0)
                    .radius(SMALL / 2.0)
                    .press(t.bg_hover)
                    .label("Steer into the current turn")
                    .with_child(icon("arrow-right", 13.0, t.text))
                    .with_child(text("Steer").size(fs_xs()).bold().fg(t.text))
                    .tap(move |shell, cx| {
                        if gate(shell, "steer queued messages", Features::TURN_QUEUE, cx) {
                            haptic(Haptic::VirtualKey, cx);
                            Session::steer(id.clone(), cx);
                        }
                    }),
            );
        }
        let id = m.id.clone();
        line = line.with_child(small_button(
            format!("drop-{}", m.id),
            "x",
            "Remove from queue",
            cx,
            move |shell, cx| {
                if gate(shell, "unqueue messages", Features::TURN_QUEUE, cx) {
                    haptic(Haptic::VirtualKey, cx);
                    Session::unqueue(id.clone(), cx);
                }
            },
        ));
        tray = tray.with_child(line);
    }
    tray
}

pub(super) fn frame_head(shell: &Shell, goal: bool, cx: &App) -> Vec<Element> {
    let messages = &Session::get(cx).messages.list;
    let busy = running(cx);
    let now = now_ms();
    let waiting: Vec<&Message> = messages
        .iter()
        .filter(|m| m.status == MessageStatus::Queued)
        .collect();
    let items = working_items(messages, busy, now);
    let plan = plan_of(messages, busy);
    let mut rows = Vec::new();
    let background = messages
        .iter()
        .filter(|m| m.status != MessageStatus::Queued)
        .any(|m| !m.background.is_empty());
    if busy || !items.is_empty() {
        let activity = working_activity(messages, busy, now);
        if goal || plan.is_some() || background || activity.tone == Tone::Waiting {
            rows.push(working_bar(shell, activity, items, plan, goal, cx));
            if let Some(steps) = plan
                && shell.screens.chat.plan_open
            {
                rows.push(plan_steps_list(steps, cx));
            }
        }
    } else if goal {
        if let Some(activity) = waiting_activity(messages) {
            rows.push(working_bar(shell, activity, items, None, true, cx));
        } else {
            rows.push(goal_row(cx));
        }
    }
    if !waiting.is_empty() {
        rows.push(queued_tray(shell, &waiting, busy, cx));
    }
    rows
}
