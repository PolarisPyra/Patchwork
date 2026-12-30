//! What the project's own checks made of a reply's turn, under the files it changed.
//!
//! Shown only for
//! a reply whose checks ran, or that the person asked to check. "Passed" is only ever a command
//! that exited zero having run something.

use crate::window::Workspace;
use quilt::button::{ButtonCustomVariant, ButtonVariants as _};
use quilt::Disableable as _;
use quilt::Sizable as _;
use quilt::Collapsible;
use patchwork_ui::icons::Spinner;
use quilt::ScrollableElement as _;
use patchwork_client::AppState;
use std::collections::HashSet;
use std::num::NonZeroUsize;
use std::sync::Arc;
use lru::LruCache;

use gpui::{AnyElement, Div, Hsla, Role, SharedString, div, prelude::*, px};
use patchwork_client::local::core::chats::{CheckStatus, Message, TurnChecks};

use patchwork_ui::icons::IconName;
use patchwork_ui::{font_mono, fs_sm, fs_xs, radius, radius_sm, Theme};
use patchwork_ui::text::full_elapsed;
use patchwork_ui::icons::icon;

const KEPT_CHECK_TOGGLES: NonZeroUsize = NonZeroUsize::MIN.saturating_add(255);
const KEPT_CHECK_ERRORS: NonZeroUsize = NonZeroUsize::MIN.saturating_add(127);

/// The cards' open details and output, and the runs asked for, by reply.
pub struct ChecksState {
    open: LruCache<String, ()>,
    output_open: LruCache<String, ()>,
    rerunning: HashSet<String>,
    errors: LruCache<String, String>,
}

impl Default for ChecksState {
    fn default() -> Self {
        Self {
            open: LruCache::new(KEPT_CHECK_TOGGLES),
            output_open: LruCache::new(KEPT_CHECK_TOGGLES),
            rerunning: HashSet::new(),
            errors: LruCache::new(KEPT_CHECK_ERRORS),
        }
    }
}

impl Workspace {
    /// Runs the checks again for a reply. The result replaces the card's data as it arrives.
    pub(crate) fn rerun_checks(&mut self, message_id: String, cx: &mut Context<Self>) {
        let Some(chat_id) = self.chat.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        self.transcript.checks.errors.pop(&message_id);
        self.transcript.checks.rerunning.insert(message_id.clone());
        self.transcript.checks.open.put(message_id.clone(), ());
        let core = Arc::clone(&self.core);
        let id = message_id.clone();
        patchwork_ui::tasks::off_thread(
            cx,
            move || core.run_checks(&chat_id, &id),
            move |this, started, cx| {
                this.transcript.checks.rerunning.remove(&message_id);
                if let Err(e) = started {
                    this.transcript.checks.errors.put(message_id, e.to_string());
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// Turns the project's checks after every task on or off.
    pub(crate) fn set_project_checks(
        &mut self,
        project_id: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        AppState::update(cx, |state| {
            state
                .settings
                .make_mut()
                .checks
                .projects
                .insert(project_id.to_string(), on);
        });
        let id = project_id.to_string();
        if let Err(e) = self
            .core
            .update_settings(|s| _ = s.checks.projects.insert(id, on))
        {
            log::warn!(error:% = e; "could not save the checks setting: {{error}}");
        }
        cx.notify();
    }
}

fn status_icon(status: CheckStatus, t: &Theme) -> AnyElement {
    let (name, color) = match status {
        CheckStatus::Running => {
            return Spinner::new()
                .with_size(gpui::px(14.))
                .color(t.text_muted)
                .into_any_element();
        }
        CheckStatus::Passed => (IconName::CheckCircle, t.success),
        CheckStatus::Failed => (IconName::XCircle, t.danger),
        CheckStatus::TimedOut => (IconName::Clock, t.warning),
        CheckStatus::NotRun => (IconName::MinusCircle, t.text_subtle),
    };
    icon(name, 14.)
        .flex_none()
        .text_color(color)
        .into_any_element()
}

/// The row's words, and how they read.
fn say(checks: &TurnChecks, t: &Theme) -> (String, Hsla) {
    let ms = checks.duration_ms;
    // A test run that takes less than a second still took a moment; "0s" would read as nothing.
    let took = if ms >= 1000 {
        format!(" · {}", full_elapsed(ms))
    } else if ms > 0 {
        format!(" · {ms}ms")
    } else {
        String::new()
    };
    let counted = match checks.tests {
        Some(1) => " · 1 test".to_string(),
        Some(n) if n > 0 => format!(" · {n} tests"),
        _ => String::new(),
    };
    let failed = checks.failures.len();
    match checks.status {
        CheckStatus::Running => ("Running checks…".into(), t.text_muted),
        CheckStatus::Passed => (format!("Checks passed{counted}{took}"), t.success),
        CheckStatus::Failed if failed == 1 => (format!("1 check failed{took}"), t.danger),
        CheckStatus::Failed if failed > 0 => (format!("{failed} checks failed{took}"), t.danger),
        CheckStatus::Failed => (format!("Checks failed{took}"), t.danger),
        CheckStatus::TimedOut => ("Checks stopped before they finished".into(), t.warning),
        CheckStatus::NotRun => ("Checks not run".into(), t.text_muted),
    }
}

/// The line under the row, for a run that named nothing as failing.
fn say_more(checks: &TurnChecks) -> String {
    let ms = checks.duration_ms;
    let took = if ms >= 1000 {
        format!(" after {}", full_elapsed(ms))
    } else {
        String::new()
    };
    match (checks.status, &checks.command) {
        (CheckStatus::Running, Some(command)) => format!("Running {command} in the project…"),
        (CheckStatus::Running, None) => "Running checks…".into(),
        (CheckStatus::Passed, Some(command)) => format!("“{command}” exited zero{took}."),
        (CheckStatus::Passed, None) => "The command exited zero.".into(),
        (CheckStatus::TimedOut, _) => {
            "It was stopped before it finished, so the result is unknown.".into()
        }
        (CheckStatus::NotRun, _) => "Nothing ran.".into(),
        (CheckStatus::Failed, _) => {
            "The output named no failures; open it to see what it said.".into()
        }
    }
}

pub fn checks_card(
    w: &Workspace,
    m: &Message,
    t: &Theme,
    cx: &mut Context<Workspace>,
) -> Option<Div> {
    let checks = m.checks.as_ref()?;
    let project_id = w.chat.as_ref()?.project_id.clone()?;
    let id = m.id.clone();
    let open = w.transcript.checks.open.contains(&id);
    let rerunning = w.transcript.checks.rerunning.contains(&id);
    let running = checks.status == CheckStatus::Running;
    let auto_on = AppState::get(cx).settings.checks.on(&project_id);
    let (title, tone) = say(checks, t);

    let summary = patchwork_ui::button(SharedString::from(format!("checks-{id}")))
        .custom(ButtonCustomVariant::new(cx).foreground(t.text))
        .accessibility_label(if open { "Hide details" } else { "Show details" })
        .aria_expanded(open)
        .min_w_0()
        .h_auto()
        .px_0()
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_x_2()
                .text_size(px(fs_sm()))
                .child(status_icon(checks.status, t))
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_color(tone)
                        .child(title),
                )
                .children(checks.command.clone().map(|command| {
                    div()
                        .id(SharedString::from(format!("checks-command-{id}")))
                        .min_w_0()
                        .truncate()
                        .font_family(font_mono())
                        .text_size(px(fs_xs()))
                        .text_color(t.text_muted)
                        .child(command)
                }))
                .child(
                    icon(
                        if open {
                            IconName::CaretDown
                        } else {
                            IconName::CaretRight
                        },
                        12.,
                    )
                    .flex_none()
                    .text_color(t.text_subtle),
                ),
        )
        .on_click(cx.listener({
            let id = id.clone();
            move |w, _, _, cx| {
                if w.transcript.checks.open.pop(&id).is_none() {
                    w.transcript.checks.open.put(id.clone(), ());
                }
                cx.notify();
            }
        }));

    let rerun = (!running).then(|| {
        let label = if rerunning {
            "Starting…"
        } else if checks.status == CheckStatus::NotRun && checks.output.is_none() {
            "Run checks"
        } else {
            "Run again"
        };
        let b = patchwork_ui::button(SharedString::from(format!("checks-rerun-{id}")))
            .small()
            .disabled(rerunning)
            .accessibility_label(label)
            .when(rerunning, |b| {
                b.child(Spinner::new().with_size(gpui::px(13.)).color(t.text_muted))
            })
            .child(label);
        if rerunning {
            b
        } else {
            let id = id.clone();
            b.on_click(cx.listener(move |w, _, _, cx| w.rerun_checks(id.clone(), cx)))
        }
    });

    let note = checks.note.clone().map(|note| {
        div()
            .text_size(px(fs_xs()))
            .text_color(t.text_muted)
            .child(note)
    });

    let details = open.then(|| {
        let reasons = if checks.failures.is_empty() {
            checks.note.is_none().then(|| {
                div()
                    .text_size(px(fs_xs()))
                    .text_color(t.text_muted)
                    .child(say_more(checks))
            })
        } else {
            Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(checks.failures.iter().map(|failure| {
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .child(div().text_color(t.danger).child(failure.name.clone()))
                            .when(!failure.detail.is_empty(), |d| {
                                d.child(
                                    div()
                                        .font_family(font_mono())
                                        .text_size(px(fs_xs()))
                                        .text_color(t.text_muted)
                                        .child(failure.detail.clone()),
                                )
                            })
                    })),
            )
        };
        let output = checks.output.clone().map(|output| {
            let shown = w.transcript.checks.output_open.contains(&id);
            let toggle = patchwork_ui::button(SharedString::from(format!("checks-output-{id}")))
                .text()
                .accessibility_label("Output")
                .aria_expanded(shown)
                .text_color(t.text_muted)
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(fs_xs()))
                        .child(icon(
                            if shown {
                                IconName::CaretDown
                            } else {
                                IconName::CaretRight
                            },
                            11.,
                        ))
                        .child("Output"),
                )
                .on_click(cx.listener({
                    let id = id.clone();
                    move |w, _, _, cx| {
                        if w.transcript.checks.output_open.pop(&id).is_none() {
                            w.transcript.checks.output_open.put(id.clone(), ());
                        }
                        cx.notify();
                    }
                }));
            div().flex().flex_col().child(toggle).when(shown, |d| {
                d.child(
                    div()
                        .mt_1p5()
                        .rounded(px(radius_sm()))
                        .overflow_hidden()
                        .bg(t.bg_editor)
                        .child(
                            div()
                                .id(SharedString::from(format!("checks-output-text-{id}")))
                                .max_h_80()
                                .px_2()
                                .py_1p5()
                                .font_family(font_mono())
                                .text_size(px(fs_xs()))
                                .child(output)
                                .overflow_y_scrollbar()
                                .id(SharedString::from(format!("checks-output-scroll-{id}"))),
                        ),
                )
            })
        });
        let project = project_id.clone();
        let auto_label = if auto_on {
            "Stop running after every task"
        } else {
            "Run after every task"
        };
        let auto_group = SharedString::from(format!("checks-auto-{id}"));
        let auto = patchwork_ui::button(auto_group.clone())
            .text()
            .accessibility_label(auto_label)
            .group(auto_group.clone())
            .text_color(t.text_muted)
            .child(
                div()
                    .text_size(px(fs_xs()))
                    .group_hover(auto_group, gpui::Styled::underline)
                    .child(auto_label),
            )
            .on_click(cx.listener(move |w, _, _, cx| w.set_project_checks(&project, !auto_on, cx)));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_0p5()
            .children(reasons)
            .children(output)
            .child(
                div()
                    .flex()
                    .items_center()
                    .text_size(px(fs_xs()))
                    .child(auto),
            )
    });

    let error = w.transcript.checks.errors.peek(&id).map(|e| {
        div()
            .id(SharedString::from(format!("checks-error-{id}")))
            .role(Role::Alert)
            .text_size(px(fs_xs()))
            .text_color(t.danger)
            .child(e.clone())
    });

    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .rounded(px(radius()))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_panel)
            .px_3()
            .py_2()
            .text_size(px(fs_sm()))
            .child(
                Collapsible::new()
                    .open(open)
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("checks-row-{id}")))
                            .role(Role::Status)
                            .aria_label(say(checks, t).0)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_x_3()
                            .gap_y_2()
                            .child(summary)
                            .child(div().flex_1())
                            .children(rerun),
                    )
                    .children(note)
                    .when_some(details, Collapsible::content),
            )
            .children(error),
    )
}
