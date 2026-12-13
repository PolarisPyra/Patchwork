//! The scheduled tasks pane drawn: each task as a card, and the list of them.

use gpui::component::button::ButtonVariants as _;
use patchwork_ui::switch;
use gpui::component::Disableable as _;
use gpui::component::Sizable as _;
use patchwork_ui::logos::agent_label;
use std::sync::Arc;

use gpui::{AnyElement, FontWeight, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::scheduled::Task;

use crate::settings::controls::{Section, alert, empty_icon_action};
use patchwork_ui::loading_row;
use crate::settings::{SettingsDialog, SettingsEvent};
use patchwork_ui::icons::IconName;
use patchwork_ui::{fs_sm, fs_xs, theme};

use patchwork_ui::icons::icon;
use super::editor::{editor};
use super::tasks::{blank, duplicate, run_history, when_label};

fn task_card(task: &Task, d: &SettingsDialog, cx: &mut Context<SettingsDialog>) -> AnyElement {
    let t = *theme(cx);
    let place = match &task.project_id {
        Some(id) => d
            .settings
            .projects
            .iter()
            .find(|p| p.id == *id)
            .map_or_else(|| "Project".to_string(), |p| p.name.clone()),
        None => "Scratch chat".to_string(),
    };
    let id = task.id.clone();
    let (run_id, toggle, remove, edit) = (id.clone(), task.clone(), id.clone(), task.clone());
    let enabled = task.enabled;
    let copy_id = task.id.clone();
    let meta = |icon_name: IconName, text: String| {
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1()
            .child(icon(icon_name, 12.))
            .child(div().truncate().child(text))
    };
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap_3()
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .px_3()
        .py_2p5()
        .child(
            div()
                .flex()
                .flex_none()
                .size_8()
                .items_center()
                .justify_center()
                .rounded_full()
                .map(|d| {
                    if enabled {
                        d.bg(t.bg_accent_soft).text_color(t.accent)
                    } else {
                        d.bg(t.bg_hover).text_color(t.text_subtle)
                    }
                })
                .child(icon(IconName::Clock, 16.)),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::BOLD)
                                .child(task.name.clone()),
                        )
                        .when(!enabled, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_size(px(fs_xs()))
                                    .text_color(t.text_muted)
                                    .child("Paused"),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .min_w_0()
                        .items_center()
                        .gap_x_3()
                        .gap_y_0p5()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(meta(
                            IconName::CalendarBlank,
                            patchwork_client::local::core::scheduled::describe_task(task),
                        ))
                        .child(meta(
                            if task.project_id.is_some() {
                                IconName::FolderSimple
                            } else {
                                IconName::ChatCircle
                            },
                            place,
                        ))
                        .child(agent_label(task.agent).to_string()),
                )
                .child(
                    div()
                        .mt_1()
                        .flex()
                        .flex_wrap()
                        .min_w_0()
                        .items_center()
                        .gap_x_3()
                        .gap_y_0p5()
                        .text_size(px(fs_xs()))
                        .text_color(t.text_subtle)
                        .child(run_history(
                            task,
                            d.scheduled.history.as_ref() == Some(&task.id),
                            cx,
                        ))
                        .when(enabled && task.trigger.is_schedule(), |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .child(format!("Next {}", when_label(task.next_run_at))),
                            )
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1p5()
                .child(
                    patchwork_ui::action_button(SharedString::from(format!("sched-run-{id}")))
                        .accessibility_label(format!("Run {} now", task.name))
                        .gap_1p5()
                        .child(icon(IconName::Play, 16.))
                        .child("Run")
                        .on_click(cx.listener(move |d, _, _, cx| {
                            let (core, id) = (Arc::clone(&d.core), run_id.clone());
                            d.scheduled.error = None;
                            d.run(
                                move || core.run_scheduled_task(&id).map(drop),
                                |d, out, cx| {
                                    d.scheduled.error = out.err().map(|e| e.to_string());
                                    cx.emit(SettingsEvent::ChatsChanged);
                                    d.list_scheduled(cx);
                                },
                                cx,
                            );
                        })),
                )
                .child(
                    patchwork_ui::action_button(SharedString::from(format!("sched-edit-{id}")))
                        .disabled(d.scheduled.editing.is_some())
                        .accessibility_label(format!("Edit {}", task.name))
                        .gap_1p5()
                        .child(icon(IconName::PencilSimple, 16.))
                        .child("Edit")
                        .on_click(cx.listener(move |d, _, _, cx| d.edit_task(edit.clone(), cx))),
                )
                .child(
                    patchwork_ui::button(SharedString::from(format!("sched-copy-{id}")))
                        .ghost()
                        .small()
                        .icon(IconName::Copy)
                        .disabled(d.scheduled.editing.is_some())
                        .accessibility_label(format!("Duplicate {} as a paused task", task.name))
                        .tooltip("Duplicate as a paused task")
                        .on_click(cx.listener(move |d, _, _, cx| {
                            if let Some(task) = d
                                .scheduled
                                .tasks
                                .iter()
                                .flatten()
                                .find(|task| task.id == copy_id)
                            {
                                d.edit_task(duplicate(task), cx);
                            }
                        })),
                )
                .child(
                    switch(
                        SharedString::from(format!("sched-on-{id}")),
                        format!("{} runs on its schedule", task.name),
                        enabled,
                        &t,
                    )
                    .on_click(cx.listener(move |d, _, _, cx| {
                        let core = Arc::clone(&d.core);
                        let task = Task {
                            enabled: !enabled,
                            ..toggle.clone()
                        };
                        d.scheduled_run(move || core.save_scheduled_task(task).map(drop), cx);
                    })),
                )
                .child(
                    patchwork_ui::button(SharedString::from(format!("sched-delete-{id}")))
                        .ghost()
                        .small()
                        .icon(IconName::Trash)
                        .accessibility_label(format!("Delete {}", task.name))
                        .tooltip(format!("Delete {}", task.name))
                        .on_click(cx.listener(move |d, _, _, cx| {
                            let (core, id) = (Arc::clone(&d.core), remove.clone());
                            if d.scheduled.editing.as_ref().is_some_and(|e| e.id == id) {
                                d.close_task(cx);
                            }
                            d.scheduled_run(move || core.remove_scheduled_task(&id), cx);
                        })),
                ),
        )
        .into_any_element()
}

pub fn render(
    d: &mut SettingsDialog,
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    if !std::mem::replace(&mut d.scheduled.asked, true) {
        d.list_scheduled(cx);
    }
    let default_agent = d.settings.default_agent();
    let tasks = d.scheduled.tasks.clone();
    let cards: Vec<_> = tasks
        .iter()
        .flatten()
        .map(|task| {
            let open = d.scheduled.history.as_ref() == Some(&task.id);
            gpui::component::collapsible::Collapsible::new()
                .open(open)
                .child(task_card(task, d, cx))
                .when(open, |section| {
                    section.content(super::tasks::history_rows(task, &t, cx))
                })
                .into_any_element()
        })
        .collect();
    let none = tasks.as_ref().is_some_and(std::vec::Vec::is_empty) && d.scheduled.editing.is_none();
    let form = editor(d, window, cx);
    let actions = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            patchwork_ui::action_button("sched-refresh")
                .accessibility_label("Refresh")
                .gap_1p5()
                // The kit's spinner takes the icon's place while the list is read again.
                .loading(d.scheduled.refreshing)
                .when(!d.scheduled.refreshing, |b| {
                    b.child(icon(IconName::ArrowsClockwise, 16.))
                })
                .child("Refresh")
                .on_click(cx.listener(|d, _, _, cx| d.list_scheduled(cx))),
        )
        .child(
            patchwork_ui::action_button("sched-new")
                .disabled(d.scheduled.editing.is_some())
                .accessibility_label("New task")
                .gap_1p5()
                .child(icon(IconName::Plus, 16.))
                .child("New task")
                .on_click(cx.listener(move |d, _, _, cx| d.edit_task(blank(default_agent), cx))),
        );
    // The empty list offers the header's New task again, as the step that fills it.
    let empty_state = empty_icon_action(
        IconName::Clock,
        "No scheduled tasks yet",
        patchwork_ui::action_button("sched-new-empty")
            .label("New task")
            .on_click(cx.listener(move |d, _, _, cx| d.edit_task(blank(default_agent), cx))),
        &t,
    );

    div()
        .flex()
        .flex_col()
        .children(
            d.scheduled
                .error
                .clone()
                .map(|e| alert("scheduled-error", e).pt_0().pb_3()),
        )
        .children(form)
        .child(
            Section::new("Scheduled tasks")
                .action(actions)
                .bare()
                .when(tasks.is_none(), |s| {
                    s.child(loading_row("Reading scheduled tasks…", &t))
                })
                .child(div().flex().flex_col().gap_2().children(cards))
                .when(none, |s| s.child(empty_state)),
        )
        .into_any_element()
}
