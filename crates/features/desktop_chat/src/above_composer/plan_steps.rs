//! A chat's plan above the composer: the steps of the reply running now.

// Rust guideline compliant 2026-11-28

use gpui::component::collapsible::Collapsible;
use gpui::component::progress::Progress;
use gpui::component::Sizable as _;
use gpui::component::spinner::Spinner;
use crate::prelude::*;
use std::time::Duration;

use gpui::{Div, FontWeight, Role, div, prelude::*, px};
use patchwork_client::local::core::chats::{PlanStep, Role as MessageRole, StepStatus};

use patchwork_design_icons::IconName;
use patchwork_design_theme::{fs_sm, radius, Theme};
use gpui::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use patchwork_design_icons::icon;
use crate::window::{is_working};

/// How long a finished list stays before it folds away.
const FOLD_MS: u64 = 1200;

/// The reply whose plan steps the strip shows, and the steps it held when they folded away.
pub struct ShownPlan {
    id: String,
    folded: Option<String>,
}

fn steps_key(steps: &[PlanStep]) -> String {
    steps
        .iter()
        .map(|s| format!("{:?} {}", s.status, s.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// A plan's title: its first heading, else "Proposed plan".
#[must_use]
pub fn plan_title(markdown: &str) -> String {
    markdown
        .lines()
        .find_map(|line| {
            let indent = line.len() - line.trim_start_matches(' ').len();
            let rest = line.trim_start_matches(' ');
            let hashes = rest.len() - rest.trim_start_matches('#').len();
            let title = rest[hashes..].strip_prefix([' ', '\t'])?.trim();
            (indent <= 3 && (1..=6).contains(&hashes) && !title.is_empty())
                .then(|| title.to_string())
        })
        .unwrap_or_else(|| "Proposed plan".to_string())
}

/// The window's plan steps methods, for any [`ChatWindow`].
pub trait PlanStepsExt: ChatWindow {
    /// The running reply's steps, kept while they fold away, and whether the strip shows them.
    /// A finished list, or one whose reply ended, stays a moment, then folds away; a new list
    /// brings it back. Lists that ended before the chat was opened are not shown.
    fn plan_steps(&mut self, cx: &mut Context<Self>) -> Vec<PlanStep> {
        let ui: &mut crate::ChatUi = self;
        let Some(chat) = &ui.chat else {
            return Vec::new();
        };
        // Queued messages wait after the reply, so they are skipped.
        let Some(last) = chat.messages.iter().rev().find(|m| !m.queued) else {
            return Vec::new();
        };
        let live = is_working(chat)
            && last.role == MessageRole::Assistant
            && last.is_streaming()
            && !last.plan.is_empty();
        if live && ui.shown_plan.as_ref().is_none_or(|s| s.id != last.id) {
            ui.shown_plan = Some(ShownPlan {
                id: last.id.clone(),
                folded: None,
            });
        }
        let shown = ui.shown_plan.as_ref();
        if last.role != MessageRole::Assistant
            || last.plan.is_empty()
            || !(live || shown.is_some_and(|s| s.id == last.id))
        {
            return Vec::new();
        }
        let steps = last.plan.clone();
        let key = steps_key(&steps);
        let over = !live || steps.iter().all(|s| s.status == StepStatus::Done);
        let folded = over && shown.is_some_and(|s| s.folded.as_deref() == Some(key.as_str()));
        if folded {
            return Vec::new();
        }
        if over && ui.plan_fold_queued.as_deref() != Some(key.as_str()) {
            ui.plan_fold_queued = Some(key.clone());
            let id = last.id.clone();
            patchwork_design_tasks::after(cx, Duration::from_millis(FOLD_MS), move |this, cx| {
                if this.plan_fold_queued.as_deref() == Some(key.as_str())
                    && let Some(shown) = this.shown_plan.as_mut().filter(|s| s.id == id)
                {
                    shown.folded = Some(key);
                    cx.notify();
                }
            });
        }
        steps
    }
}

impl<W: ChatWindow> PlanStepsExt for W {}

fn step_icon(status: StepStatus, t: &Theme) -> gpui::AnyElement {
    let slot = div().flex_none().mt_0p5();
    match status {
        StepStatus::Done => slot
            .child(icon(IconName::Check, 14.).text_color(t.accent_text))
            .into_any_element(),
        StepStatus::Running => slot
            .child(
                Spinner::new()
                    .icon(gpui::component::IconName::LoaderCircle)
                    .with_size(gpui::px(14.))
                    .color(t.accent_text),
            )
            .into_any_element(),
        StepStatus::Error => slot
            .child(icon(IconName::XCircle, 14.).text_color(t.danger))
            .into_any_element(),
        StepStatus::Pending => slot
            .child(icon(IconName::Circle, 14.).text_color(t.text_subtle))
            .into_any_element(),
    }
}

/// How much of the plan is done, as the kit's `Progress` takes it: 0 to 100.
fn done_percent(steps: &[PlanStep]) -> f32 {
    if steps.is_empty() {
        return 0.;
    }
    let done = steps
        .iter()
        .filter(|s| s.status == StepStatus::Done)
        .count();
    done as f32 * 100. / steps.len() as f32
}

/// The agent's plan above the composer: how far it got, opening on its steps. It arrives as one
/// line: arriving open took height from the chat at every step and moved it up.
pub fn plan_panel<W: ChatWindow>(
    w: &mut W,
    steps: &[PlanStep],
    t: &Theme,
    cx: &mut Context<W>,
) -> Div {
    let open = w.plan_open;
    let done = steps
        .iter()
        .filter(|s| s.status == StepStatus::Done)
        .count();
    // An agent can leave a step running while it moves on to a later one; the latest running step
    // is the one it is on. A stopped turn puts its running step back to pending, and the header
    // keeps naming it.
    let running = steps.iter().rev().find(|s| s.status == StepStatus::Running);
    if let Some(running) = running {
        w.plan_last_running = Some(running.text.clone());
    }
    let current = running
        .or_else(|| {
            steps.iter().find(|s| {
                Some(&s.text) == w.plan_last_running.as_ref() && s.status == StepStatus::Pending
            })
        })
        .or_else(|| steps.iter().find(|s| s.status == StepStatus::Pending));
    let fg = t.text;
    div()
        .mb_1p5()
        .rounded(px(radius()))
        .border_1()
        .border_color(t.border)
        .bg(t.bg_panel)
        .text_size(px(fs_sm()))
        .child(
            Collapsible::new()
                .open(open)
                .child(
                    Button::new("plan-steps")
                        .custom(ButtonCustomVariant::new(cx).foreground(fg))
                        .accessibility_label("Tasks")
                        .aria_expanded(open)
                        .w_full()
                        .min_w_0()
                        .h_auto()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(0.))
                        .text_color(t.text_muted)
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(fs_sm()))
                                .child(icon(IconName::ListChecks, 14.).flex_none())
                                .child(
                                    div()
                                        .flex_none()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(t.text)
                                        .child(format!("Tasks {done}/{}", steps.len())),
                                )
                                .children(current.map(|s| {
                                    div().flex_1().min_w_0().truncate().child(s.text.clone())
                                }))
                                .when(!steps.is_empty(), |b| {
                                    b.child(
                                        Progress::new("plan-progress")
                                            .small()
                                            .value(done_percent(steps))
                                            .color(t.accent_text)
                                            .accessibility_label("Tasks done")
                                            .ml_auto()
                                            .flex_none()
                                            .w_16(),
                                    )
                                })
                                .child(
                                    icon(
                                        if open {
                                            IconName::CaretDown
                                        } else {
                                            IconName::CaretRight
                                        },
                                        12.,
                                    )
                                    .flex_none(),
                                ),
                        )
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.plan_open = !w.plan_open;
                            cx.notify();
                        })),
                )
                .when(open, |c| {
                    c.content(
                        div()
                            .id("plan-step-list")
                            .role(Role::List)
                            .aria_label("Tasks")
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .border_t_1()
                            .border_color(t.border)
                            .px_3()
                            .py_2p5()
                            .children(steps.iter().map(|step| {
                                div()
                                    .flex()
                                    .items_start()
                                    .gap_2()
                                    .child(step_icon(step.status, t))
                                    .child(step.text.clone())
                            })),
                    )
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{done_percent, plan_title};
    use patchwork_client::local::core::chats::{PlanStep, StepStatus};

    fn step(status: StepStatus) -> PlanStep {
        PlanStep {
            text: format!("{status:?}"),
            status,
        }
    }

    #[test]
    fn no_steps_is_no_progress() {
        assert!(done_percent(&[]).abs() < f32::EPSILON);
    }

    #[test]
    fn only_done_steps_count() {
        let steps = [
            step(StepStatus::Done),
            step(StepStatus::Running),
            step(StepStatus::Error),
            step(StepStatus::Pending),
        ];
        assert!((done_percent(&steps) - 25.).abs() < f32::EPSILON);
    }

    #[test]
    fn a_finished_plan_is_full() {
        let steps = [step(StepStatus::Done), step(StepStatus::Done)];
        assert!((done_percent(&steps) - 100.).abs() < f32::EPSILON);
    }

    #[test]
    fn title_is_the_first_heading() {
        assert_eq!(plan_title("intro\n## Ship it\n# Later"), "Ship it");
        assert_eq!(plan_title("    # code, not a heading"), "Proposed plan");
        assert_eq!(plan_title("#nospace"), "Proposed plan");
    }
}
