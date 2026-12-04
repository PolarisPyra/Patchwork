//! A CLI's environment variables on its Details page: the ones it reads, each with a switch and
//! a value, the user's own, and Restart CLI and Check, which apply them and say whether the
//! processes that are up have them.

// Rust guideline compliant 2026-11-29

use gpui::component::Sizable as _;
use patchwork_design_theme::switch;
use gpui::component::button::ButtonVariants as _;
use gpui::{AnyElement, Role, SharedString, Window, div, prelude::*, px};
use patchwork_client::local::core::orchestration::{EnvCheck, Restarted};
use patchwork_client::local::core::provider::AgentKind;
use patchwork_client::local::core::provider::cli_info::EnvOption;
use patchwork_client::local::core::settings::AgentVar;
use patchwork_design_theme::icons::IconName;
use patchwork_design_theme::{font_mono, fs_sm, fs_xs, radius, theme};
use patchwork_design_theme::logos::agent_label;

use crate::settings::SettingsDialog;
use crate::settings::controls::{accent_tag, success_alert, warning_alert};

/// The prefix of the section's fields, dropped with the page.
pub(super) const FIELDS: &str = "cli-env-";
/// The width of a variable's value field.
const VALUE_WIDTH: f32 = 180.;
/// The width of a variable's own name field.
const NAME_WIDTH: f32 = 220.;

/// What Restart CLI or Check last said.
pub(super) enum Note {
    /// Everything is applied.
    Done(String),
    /// Something waits on a restart or a reply.
    Waiting(String),
}

/// One row: a variable the CLI reads, or one of the user's own.
struct Row {
    name: String,
    value: String,
    on: bool,
    /// What it does; None for the user's own, whose name can be changed and which can be deleted.
    option: Option<EnvOption>,
}

/// The rows of `kind`'s section: the variables `offered`, as saved or else as they come, then the
/// user's own.
fn rows(saved: &[AgentVar], offered: &[EnvOption]) -> Vec<Row> {
    let listed = offered.iter().map(|o| {
        let var = saved.iter().find(|v| v.name == o.name);
        Row {
            name: o.name.to_string(),
            value: var.map_or_else(|| o.value.to_string(), |v| v.value.clone()),
            on: var.is_some_and(|v| v.on),
            option: Some(*o),
        }
    });
    let own = saved
        .iter()
        .filter(|v| !offered.iter().any(|o| o.name == v.name))
        .map(|v| Row {
            name: v.name.clone(),
            value: v.value.clone(),
            on: v.on,
            option: None,
        });
    listed.chain(own).collect()
}

/// A name for a new variable that none of `saved` has.
fn new_name(saved: &[AgentVar]) -> String {
    let taken = |name: &str| saved.iter().any(|v| v.name == name);
    let mut name = "NAME".to_string();
    let mut n = 2;
    while taken(&name) {
        name = format!("NAME_{n}");
        n += 1;
    }
    name
}

/// What Check says of `check`, for the CLI `title`.
fn check_note(title: &str, check: &EnvCheck) -> Note {
    match (check.processes(), check.outdated) {
        (0, _) => Note::Done(format!(
            "No {title} process is running. The next message starts one with these variables."
        )),
        (n, 0) => Note::Done(format!(
            "Applied: {} running {title} {} these variables.",
            n,
            if n == 1 {
                "process has"
            } else {
                "processes have"
            }
        )),
        (n, outdated) => Note::Waiting(format!(
            "{outdated} of {n} running {title} {} other values for {}. Restart the CLI to apply \
             them.",
            if n == 1 {
                "process has"
            } else {
                "processes have"
            },
            check.differing.join(", ")
        )),
    }
}

/// What Restart CLI says of `done`, for the CLI `title`.
fn restart_note(title: &str, done: Restarted) -> Note {
    let plural = |n: usize| if n == 1 { "process" } else { "processes" };
    match (done.stopped, done.after_reply) {
        (0, 0) => Note::Done(format!(
            "No {title} process was running. The next message starts one with these variables."
        )),
        (stopped, 0) => Note::Done(format!(
            "Stopped {stopped} idle {title} {}. Each chat's next message starts it with these \
             variables.",
            plural(stopped)
        )),
        (stopped, waiting) => Note::Waiting(format!(
            "Stopped {stopped} idle {title} {}. {waiting} replying {} once the reply ends.",
            plural(stopped),
            if waiting == 1 {
                "process restarts"
            } else {
                "processes restart"
            }
        )),
    }
}

impl SettingsDialog {
    /// Saves `kind`'s variable `name` as `change` leaves it, adding it first with `default` as its
    /// value, switched off, when it is not saved yet.
    fn set_agent_var(
        &mut self,
        kind: AgentKind,
        name: &str,
        default: &str,
        change: impl FnOnce(&mut AgentVar),
        cx: &mut Context<Self>,
    ) {
        let name = name.to_string();
        let default = default.to_string();
        self.update(
            move |s| {
                let vars = s.agent_env.entry(kind).or_default();
                let at = vars.iter().position(|v| v.name == name).unwrap_or_else(|| {
                    vars.push(AgentVar {
                        name,
                        value: default,
                        on: false,
                    });
                    vars.len() - 1
                });
                change(&mut vars[at]);
            },
            cx,
        );
    }

    /// Renames `kind`'s variable `old` to `next`, unless another has that name.
    fn rename_agent_var(&mut self, kind: AgentKind, old: &str, next: &str, cx: &mut Context<Self>) {
        let next = next.trim().to_string();
        let taken = self
            .settings
            .agent_env
            .get(&kind)
            .is_some_and(|vars| vars.iter().any(|v| v.name == next));
        if next.is_empty() || next == old || taken {
            cx.notify();
            return;
        }
        self.set_agent_var(kind, old, "", |v| v.name = next, cx);
    }

    fn delete_agent_var(&mut self, kind: AgentKind, name: &str, cx: &mut Context<Self>) {
        let name = name.to_string();
        self.update(
            move |s| {
                if let Some(vars) = s.agent_env.get_mut(&kind) {
                    vars.retain(|v| v.name != name);
                }
            },
            cx,
        );
    }

    fn add_agent_var(&mut self, kind: AgentKind, cx: &mut Context<Self>) {
        self.update(
            move |s| {
                let vars = s.agent_env.entry(kind).or_default();
                let name = new_name(vars);
                vars.push(AgentVar {
                    name,
                    value: String::new(),
                    on: true,
                });
            },
            cx,
        );
    }

    /// Restarts the open CLI's processes, so they take its variables as set now.
    fn restart_cli(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.details_kind() else {
            return;
        };
        let done = self.core.restart_cli(kind);
        if let Some(details) = self.providers.details.as_mut() {
            details.env_differing.clear();
            details.env_note = Some(restart_note(agent_label(kind), done));
        }
        cx.notify();
    }

    /// Checks whether the open CLI's processes have its variables as set now.
    fn check_cli_env(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.details_kind() else {
            return;
        };
        let check = self.core.check_cli_env(kind);
        if let Some(details) = self.providers.details.as_mut() {
            details.env_note = Some(check_note(agent_label(kind), &check));
            details.env_differing = check.differing;
        }
        cx.notify();
    }
}

/// The section for `kind`, offering `offered`.
pub(super) fn section(
    d: &mut SettingsDialog,
    kind: AgentKind,
    offered: &[EnvOption],
    window: &mut Window,
    cx: &mut Context<SettingsDialog>,
) -> AnyElement {
    let t = *theme(cx);
    let saved = d.settings.agent_env.get(&kind).cloned().unwrap_or_default();
    let (note, differing) = d
        .providers
        .details
        .as_ref()
        .map(|x| {
            let note = x.env_note.as_ref().map(|n| match n {
                Note::Done(text) => success_alert("cli-env-note", text.clone()),
                Note::Waiting(text) => warning_alert("cli-env-note", text.clone()),
            });
            (note, x.env_differing.clone())
        })
        .unwrap_or_default();

    let list: Vec<_> = rows(&saved, offered)
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let name = row.name.clone();
            let default = row.option.map_or("", |o| o.value);
            let flip = {
                let name = name.clone();
                let on = row.on;
                cx.listener(move |d, _, _, cx| {
                    d.set_agent_var(kind, &name, default, |v| v.on = !on, cx);
                })
            };
            let toggle = switch(
                SharedString::from(format!("{FIELDS}on-{name}")),
                format!("Start with {name}"),
                row.on,
                &t,
            )
            .on_click(flip);
            let value = d.text_field(
                format!("{FIELDS}value-{i}"),
                format!("{name} value"),
                &row.value,
                "Value",
                Some(VALUE_WIDTH),
                {
                    let name = name.clone();
                    move |d, next, cx| d.set_agent_var(kind, &name, default, |v| v.value = next, cx)
                },
                window,
                cx,
            );
            let label = if let Some(option) = row.option {
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(font_mono())
                                    .text_size(px(fs_sm()))
                                    .child(name.clone()),
                            )
                            .when(differing.contains(&name), |r| {
                                r.child(accent_tag("Restart to apply", &t))
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(fs_xs()))
                            .text_color(t.text_muted)
                            .child(option.detail),
                    )
                    .into_any_element()
            } else {
                let old = name.clone();
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(d.text_field(
                        format!("{FIELDS}name-{i}"),
                        "Variable name",
                        &name,
                        "NAME",
                        Some(NAME_WIDTH),
                        move |d, next, cx| d.rename_agent_var(kind, &old, &next, cx),
                        window,
                        cx,
                    ))
                    .when(differing.contains(&name), |r| {
                        r.child(accent_tag("Restart to apply", &t))
                    })
                    .into_any_element()
            };
            let delete = row.option.is_none().then(|| {
                let name = name.clone();
                patchwork_design_theme::button(SharedString::from(format!("{FIELDS}delete-{i}")))
                    .ghost()
                    .small()
                    .icon(IconName::X)
                    .accessibility_label(format!("Delete {name}"))
                    .tooltip(format!("Delete {name}"))
                    .on_click(cx.listener(move |d, _, _, cx| d.delete_agent_var(kind, &name, cx)))
            });
            div()
                .id(SharedString::from(format!("{FIELDS}row-{name}")))
                .role(Role::ListItem)
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .when(i > 0, |r| r.border_t_1().border_color(t.border))
                .child(toggle)
                .child(label)
                .child(value)
                .children(delete)
        })
        .collect();

    let buttons = div()
        .flex()
        .flex_none()
        .gap_1p5()
        .child(
            patchwork_design_theme::action_button("cli-env-check")
                .label("Check")
                .accessibility_label("Check the variables are applied")
                .on_click(cx.listener(|d, _, _, cx| d.check_cli_env(cx))),
        )
        .child(
            patchwork_design_theme::action_button("cli-env-restart")
                .label("Restart CLI")
                .on_click(cx.listener(|d, _, _, cx| d.restart_cli(cx))),
        )
        .child(
            patchwork_design_theme::action_button("cli-env-add")
                .label("Add")
                .accessibility_label("Add a variable")
                .on_click(cx.listener(move |d, _, _, cx| d.add_agent_var(kind, cx))),
        );

    // Drawn under its own tab, so the tab names it and the hint sits beside the buttons.
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .pb_3()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(px(fs_sm()))
                        .text_color(t.text_muted)
                        .child(
                            "The CLI reads these when it starts. Restart it to apply a change \
                             to the chats it is running in.",
                        ),
                )
                .child(buttons),
        )
        .children(note.map(gpui::Styled::pb_3))
        .child(
            div()
                .id("cli-env")
                .role(Role::List)
                .aria_label("Environment variables")
                .overflow_hidden()
                .rounded(px(radius()))
                .border_1()
                .border_color(t.border)
                .children(list),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use patchwork_client::local::core::orchestration::{EnvCheck, Restarted};
    use patchwork_client::local::core::provider::cli_info::EnvOption;
    use patchwork_client::local::core::settings::AgentVar;

    use super::{Note, check_note, new_name, restart_note, rows};

    const OFFERED: &[EnvOption] = &[
        EnvOption {
            name: "A",
            value: "1",
            detail: "a",
        },
        EnvOption {
            name: "B",
            value: "",
            detail: "b",
        },
    ];

    fn var(name: &str, value: &str, on: bool) -> AgentVar {
        AgentVar {
            name: name.into(),
            value: value.into(),
            on,
        }
    }

    #[test]
    fn the_offered_variables_come_first_then_the_users_own() {
        let saved = [var("MINE", "x", true), var("B", "2", true)];
        let rows = rows(&saved, OFFERED);
        let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "MINE"]);
        assert_eq!((rows[0].value.as_str(), rows[0].on), ("1", false));
        assert_eq!((rows[1].value.as_str(), rows[1].on), ("2", true));
        assert!(rows[2].option.is_none());
    }

    #[test]
    fn a_new_variable_takes_a_free_name() {
        assert_eq!(new_name(&[]), "NAME");
        assert_eq!(
            new_name(&[var("NAME", "", true), var("NAME_2", "", true)]),
            "NAME_3"
        );
    }

    fn text(note: &Note) -> (&str, bool) {
        match note {
            Note::Done(t) => (t, true),
            Note::Waiting(t) => (t, false),
        }
    }

    #[test]
    fn check_says_which_variables_wait_on_a_restart() {
        let check = EnvCheck {
            applied: 1,
            outdated: 1,
            differing: vec!["A".into()],
        };
        let note = check_note("Claude Code", &check);
        let (said, done) = text(&note);
        assert!(!done);
        assert!(said.contains("1 of 2") && said.contains("for A."), "{said}");
        let idle = check_note("Claude Code", &EnvCheck::default());
        let (said, done) = text(&idle);
        assert!(done && said.starts_with("No Claude Code process"), "{said}");
    }

    #[test]
    fn restart_says_what_it_stopped_and_what_waits() {
        let note = restart_note(
            "Codex",
            Restarted {
                stopped: 2,
                after_reply: 1,
            },
        );
        let (said, done) = text(&note);
        assert!(!done);
        assert_eq!(
            said,
            "Stopped 2 idle Codex processes. 1 replying process restarts once the reply ends."
        );
    }
}
